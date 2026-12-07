//! Lock-free SPSC ring payloads, timeline markers, audio events, and shared
//! atomic transport controls between the decoder thread and real-time sink.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rtrb::{Consumer, Producer, RingBuffer};
use timbre_client_kernel::PlaybackClock;

/// Number of interleaved stereo floats per frame (`L`, `R`).
pub(crate) const STEREO_CHANNELS: usize = 2;
/// Duration of PCM audio buffered in the lock-free `rtrb` ring (2 seconds).
pub const PCM_RING_SECONDS: usize = 2;
/// Capacity of the lock-free SPSC timeline marker ring.
pub const MARKER_RING_CAPACITY: usize = 256;
/// Capacity of each lock-free SPSC audio event ring.
pub const EVENT_RING_CAPACITY: usize = 128;

/// Kind of timeline boundary emitted by the decoder worker into the marker ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    /// Beginning of a newly loaded or gaplessly stitched track.
    TrackStart,
    /// Discontinuous seek landing within the active track.
    Seek,
    /// Stall-recovery fallback stream splice point.
    FallbackSplice,
    /// Output sample rate changed mid-track (e.g. live DAC switch).
    RateChange,
    /// Active load/seek failed; drain stale audio and return sink to Stopped.
    AbortTrack,
    /// Final frame boundary of an outgoing track.
    EndOfTrack,
}

/// Sample-accurate timeline marker paired with the PCM ring frame index.
///
/// Consumed inside [`timbre_client_kernel::AudioDsp::render_pcm`] as `consumed_ring_frames`
/// reaches `ring_frame_idx`, keeping [`PlaybackClock`] and UI events aligned
/// to the exact sample leaving the DAC rather than the decoder thread ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineMarker {
    /// Cumulative stereo frame index in the PCM ring where this event occurs.
    pub ring_frame_idx: u64,
    /// Playback generation token owning this marker.
    pub generation_id: u64,
    /// Caller-assigned opaque track key identifying the track.
    pub track_key: u64,
    /// Track position in frames at `sample_rate` corresponding to `ring_frame_idx`.
    pub track_sample_offset: u64,
    /// Output sample rate in Hz used for `track_sample_offset`.
    pub sample_rate: u32,
    /// Known track duration in milliseconds (`0` when unknown).
    pub duration_ms: u64,
    /// Queue generation that authorized a gaplessly stitched `TrackStart` (`None` for explicit loads).
    pub stitched_queue_gen: Option<u64>,
    /// Boundary event kind.
    pub kind: MarkerKind,
}

pub use timbre_client_kernel::AudioEvent;

#[derive(Debug, Default)]
struct ActiveCancelState {
    seq: u64,
    track_key: u64,
    flag: Option<Arc<AtomicBool>>,
}

/// Shared control block connecting [`crate::AudioEngine`], decoder worker,
/// [`crate::AudioSink`], and desktop/mobile output drivers.
///
/// The real-time sink touches ONLY the lock-free atomic fields and [`PlaybackClock`].
#[derive(Debug)]
pub struct SharedControl {
    pub(crate) target_generation: Arc<AtomicU64>,
    load_generation: Arc<AtomicU64>,
    pub(crate) queue_generation: AtomicU64,
    pub(crate) playing: AtomicBool,
    pub(crate) stopped: AtomicBool,
    pub(crate) muted_for_swap: AtomicBool,
    pub(crate) sink_faded_out: AtomicBool,
    pub(crate) volume_bits: AtomicU32,
    pub(crate) output_sample_rate: AtomicU32,
    pub(crate) sink_active_generation: AtomicU64,
    pub(crate) sink_consumed_ring_frames: AtomicU64,
    pub(crate) rejected_stitched_track_key: AtomicU64,
    pub(crate) loading_track_key: AtomicU64,
    pub(crate) clock: Arc<PlaybackClock>,
    // Control-plane only (never touched on the real-time AudioSink thread).
    active_cancel: Mutex<ActiveCancelState>,
    preload_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

impl SharedControl {
    pub(crate) fn new(output_sample_rate: u32, clock: Arc<PlaybackClock>) -> Self {
        let initial_gen = clock.generation_id().max(1);
        let initial_vol = f32::from(clock.volume_milli()) / 1_000.0;
        Self {
            target_generation: Arc::new(AtomicU64::new(initial_gen)),
            load_generation: Arc::new(AtomicU64::new(1)),
            queue_generation: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            stopped: AtomicBool::new(true),
            muted_for_swap: AtomicBool::new(false),
            sink_faded_out: AtomicBool::new(true),
            volume_bits: AtomicU32::new(initial_vol.clamp(0.0, 1.0).to_bits()),
            output_sample_rate: AtomicU32::new(output_sample_rate.max(8_000)),
            sink_active_generation: AtomicU64::new(initial_gen),
            sink_consumed_ring_frames: AtomicU64::new(0),
            rejected_stitched_track_key: AtomicU64::new(0),
            loading_track_key: AtomicU64::new(0),
            clock,
            active_cancel: Mutex::new(ActiveCancelState::default()),
            preload_cancel: Mutex::new(None),
        }
    }

    /// Signal the real-time sink to run an 8 ms cosine fade-out before an OS audio
    /// device swap.
    pub fn begin_device_swap(&self) {
        self.sink_faded_out.store(false, Ordering::Release);
        self.muted_for_swap.store(true, Ordering::Release);
    }

    /// Returns `true` once the real-time sink has completed its device-swap fade-out.
    pub fn is_faded_out(&self) -> bool {
        self.sink_faded_out.load(Ordering::Acquire)
    }

    /// Re-enable audio output after an OS device swap, triggering an 8 ms cosine fade-in.
    pub fn end_device_swap(&self, new_sample_rate: u32) {
        let clamped = new_sample_rate.max(8_000);
        self.output_sample_rate.store(clamped, Ordering::Release);
        self.muted_for_swap.store(false, Ordering::Release);
    }

    /// Atomically pause playback from a real-time OS disconnect callback (wait-free).
    pub fn pause_for_disconnect(&self) {
        self.playing.store(false, Ordering::Release);
    }

    /// Returns `true` when transport has been explicitly stopped.
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Shared lock-free [`PlaybackClock`].
    pub fn clock(&self) -> &Arc<PlaybackClock> {
        &self.clock
    }

    /// Current target output sample rate in Hz.
    pub fn output_sample_rate(&self) -> u32 {
        self.output_sample_rate.load(Ordering::Acquire)
    }

    /// Update the target output sample rate in Hz (used on rollback or live switch).
    pub fn set_output_sample_rate(&self, sample_rate: u32) {
        self.output_sample_rate
            .store(sample_rate.max(8_000), Ordering::Release);
    }

    /// Current target playback generation token.
    pub fn target_generation(&self) -> u64 {
        self.target_generation.load(Ordering::Acquire)
    }

    /// Current queue generation token used to invalidate stale preloads.
    pub fn queue_generation(&self) -> u64 {
        self.queue_generation.load(Ordering::Acquire)
    }

    /// Most recent generation token observed by [`crate::AudioSink`].
    pub fn sink_active_generation(&self) -> u64 {
        self.sink_active_generation.load(Ordering::Acquire)
    }

    pub(crate) fn load_generation_ref(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.load_generation)
    }

    pub(crate) fn load_generation(&self) -> u64 {
        self.load_generation.load(Ordering::Acquire)
    }

    pub(crate) fn bump_generation_for_load_track(&self, track_key: u64) -> u64 {
        let _ = self.load_generation.fetch_add(1, Ordering::AcqRel);
        let next_gen = self.target_generation.fetch_add(1, Ordering::AcqRel) + 1;
        {
            let mut guard = self
                .active_cancel
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.seq = guard.seq.saturating_add(1);
            guard.track_key = track_key;
            if let Some(prev) = guard.flag.take() {
                prev.store(true, Ordering::Release);
            }
        }
        self.cancel_preload_source();
        next_gen
    }

    pub(crate) fn bump_generation_for_seek(&self) -> (u64, u64) {
        let next_gen = self.target_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let cancel_seq = self.cancel_active_source();
        (next_gen, cancel_seq)
    }

    pub(crate) fn bump_generation_for_rate_switch(&self) -> u64 {
        self.target_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn install_active_cancel(&self, track_key: u64, flag: Arc<AtomicBool>) {
        let mut guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.track_key = track_key;
        if let Some(prev) = guard.flag.replace(flag) {
            prev.store(true, Ordering::Release);
        }
    }

    pub(crate) fn clear_active_cancel(&self) {
        let mut guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.track_key = 0;
        if let Some(prev) = guard.flag.take() {
            prev.store(true, Ordering::Release);
        }
    }

    pub(crate) fn cancel_active_source(&self) -> u64 {
        let mut guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.seq = guard.seq.saturating_add(1);
        if let Some(prev) = guard.flag.take() {
            prev.store(true, Ordering::Release);
        }
        guard.seq
    }

    /// Cancel the active source only when the decoder is still on `expected_track_key`.
    /// Returns `None` when the decoder already finished or stitched past `expected_track_key`.
    pub(crate) fn cancel_active_source_for_track(&self, expected_track_key: u64) -> Option<u64> {
        let mut guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.track_key != expected_track_key {
            return None;
        }
        guard.seq = guard.seq.saturating_add(1);
        if let Some(prev) = guard.flag.take() {
            prev.store(true, Ordering::Release);
        }
        Some(guard.seq)
    }

    pub(crate) fn try_rearm_active_cancel(
        &self,
        expected_seq: u64,
        flag: &Arc<AtomicBool>,
    ) -> bool {
        let mut guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.seq != expected_seq {
            return false;
        }
        flag.store(false, Ordering::Release);
        guard.flag = Some(Arc::clone(flag));
        true
    }

    pub(crate) fn is_cancel_superseded(&self, cancel_seq: u64) -> bool {
        let guard = self
            .active_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.seq > cancel_seq
    }

    pub(crate) fn install_preload_cancel(&self, flag: Arc<AtomicBool>) {
        let mut guard = self
            .preload_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(prev) = guard.replace(flag) {
            prev.store(true, Ordering::Release);
        }
    }

    pub(crate) fn cancel_preload_source(&self) {
        let mut guard = self
            .preload_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(prev) = guard.take() {
            prev.store(true, Ordering::Release);
        }
    }

    pub(crate) fn promote_preload_cancel(&self, track_key: u64, preload_flag: Arc<AtomicBool>) {
        {
            let mut preload_guard = self
                .preload_cancel
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if preload_guard
                .as_ref()
                .is_some_and(|cur| Arc::ptr_eq(cur, &preload_flag))
            {
                let _ = preload_guard.take();
            }
        }
        self.install_active_cancel(track_key, preload_flag);
    }
}

pub(crate) struct RingBundle {
    pub(crate) pcm_tx: Producer<f32>,
    pub(crate) pcm_rx: Consumer<f32>,
    pub(crate) marker_tx: Producer<TimelineMarker>,
    pub(crate) marker_rx: Consumer<TimelineMarker>,
    pub(crate) sink_event_tx: Producer<AudioEvent>,
    pub(crate) sink_event_rx: Consumer<AudioEvent>,
    pub(crate) worker_event_tx: Producer<AudioEvent>,
    pub(crate) worker_event_rx: Consumer<AudioEvent>,
}

pub(crate) fn create_rings(output_sample_rate: u32) -> RingBundle {
    let rate = usize::try_from(output_sample_rate.max(8_000)).unwrap_or(48_000);
    // Size the PCM ring for at least 2 seconds of interleaved stereo at max 96 kHz
    // or the configured rate, whichever is larger, so live device rate switches
    // never leave an undersized ring.
    let min_frames = rate.max(96_000).saturating_mul(PCM_RING_SECONDS);
    let pcm_capacity = min_frames.saturating_mul(STEREO_CHANNELS);
    let (pcm_tx, pcm_rx) = RingBuffer::new(pcm_capacity);
    let (marker_tx, marker_rx) = RingBuffer::new(MARKER_RING_CAPACITY);
    let (sink_event_tx, sink_event_rx) = RingBuffer::new(EVENT_RING_CAPACITY);
    let (worker_event_tx, worker_event_rx) = RingBuffer::new(EVENT_RING_CAPACITY);
    RingBundle {
        pcm_tx,
        pcm_rx,
        marker_tx,
        marker_rx,
        sink_event_tx,
        sink_event_rx,
        worker_event_tx,
        worker_event_rx,
    }
}

pub(crate) fn samples_to_ms(samples: u64, sample_rate: u32) -> u64 {
    let ms = (u128::from(samples) * 1_000) / u128::from(sample_rate.max(1));
    u64::try_from(ms).unwrap_or(u64::MAX)
}
