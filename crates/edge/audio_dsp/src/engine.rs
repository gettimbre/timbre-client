//! Control handle for the dedicated decoder/DSP worker thread.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use rtrb::Consumer;
use timbre_client_kernel::{Fallible, Logger, PlaybackClock, PlaybackState};

pub use crate::engine_types::{FallbackSplice, LoadTrack, PreloadTrack, SeekResult};
use crate::events::failures;
use crate::gain::{GainConfig, ReplayGainMode};
use crate::ring::{AudioEvent, SharedControl, create_rings};
use crate::sink::AudioSink;
use crate::worker::{DecoderWorker, WorkerCmd};

/// Host control handle for the dedicated decoder/DSP worker thread.
pub struct AudioEngine {
    cmd_tx: Sender<WorkerCmd>,
    control: Arc<SharedControl>,
    sink_event_rx: Consumer<AudioEvent>,
    worker_event_rx: Consumer<AudioEvent>,
    gain_config: GainConfig,
    worker: Option<JoinHandle<()>>,
}

impl AudioEngine {
    /// Start the dedicated decoder/DSP OS thread and return the paired
    /// (`AudioEngine`, [`AudioSink`]).
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the OS thread cannot be spawned.
    pub fn new(
        output_sample_rate: u32,
        clock: Arc<PlaybackClock>,
        logger: Arc<dyn Logger>,
    ) -> Fallible<(Self, AudioSink)> {
        let rate = output_sample_rate.max(8_000);
        let control = Arc::new(SharedControl::new(rate, clock));
        let rings = create_rings(rate);
        let (cmd_tx, cmd_rx) = mpsc::channel();

        let sink = AudioSink::new(
            rings.pcm_rx,
            rings.marker_rx,
            rings.sink_event_tx,
            Arc::clone(&control),
            rate,
        );

        let worker_state = DecoderWorker::new(
            cmd_rx,
            rings.pcm_tx,
            rings.marker_tx,
            rings.worker_event_tx,
            Arc::clone(&control),
            logger,
            rate,
        );

        let handle = thread::Builder::new()
            .name("timbre-audio-decoder".to_owned())
            .spawn(move || worker_state.run())
            .map_err(|_| failures::engine_closed())?;

        Ok((
            Self {
                cmd_tx,
                control,
                sink_event_rx: rings.sink_event_rx,
                worker_event_rx: rings.worker_event_rx,
                gain_config: GainConfig::default(),
                worker: Some(handle),
            },
            sink,
        ))
    }

    /// Load a new primary track, bumping playback generation and draining stale audio.
    ///
    /// Returns the newly active playback generation token.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn load(&self, request: LoadTrack) -> Fallible<u64> {
        self.load_at_origin(request, 0)
    }

    /// Load a primary track whose encoded stream already starts at `origin_ms`
    /// (for example a server-side transcoded stream reporting `X-Timbre-Start-Ms`).
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn load_at_origin(&self, request: LoadTrack, origin_ms: u64) -> Fallible<u64> {
        self.control
            .loading_track_key
            .store(request.track_key, Ordering::Release);
        let generation_id = self
            .control
            .bump_generation_for_load_track(request.track_key);
        self.control.stopped.store(false, Ordering::Release);
        self.cmd_tx
            .send(WorkerCmd::Load {
                track_key: request.track_key,
                source: request.source,
                replay_gain: request.replay_gain,
                duration_ms: request.duration_ms,
                start_offset_ms: request.start_offset_ms,
                origin_ms,
                generation_id,
            })
            .map_err(|_| failures::engine_closed())?;
        Ok(generation_id)
    }

    /// Preload the next track for seamless gapless transition guarded by `queue_generation`.
    ///
    /// Stale preloads whose `queue_generation` is older than the current queue generation
    /// are ignored automatically without interrupting newer queue state.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn preload_next(&self, request: PreloadTrack) -> Fallible {
        let prev = self
            .control
            .queue_generation
            .fetch_max(request.queue_generation, Ordering::AcqRel);
        if request.queue_generation < prev {
            return Ok(());
        }
        self.control.cancel_preload_source();
        self.cmd_tx
            .send(WorkerCmd::PreloadNext {
                track_key: request.track_key,
                source: request.source,
                replay_gain: request.replay_gain,
                duration_ms: request.duration_ms,
                queue_generation: request.queue_generation,
            })
            .map_err(|_| failures::engine_closed())
    }

    /// Advance the queue generation token, cancelling any queued or pre-stitched gapless track.
    pub fn set_queue_generation(&self, queue_generation: u64) {
        let prev = self
            .control
            .queue_generation
            .fetch_max(queue_generation, Ordering::SeqCst);
        if queue_generation >= prev {
            self.control.cancel_preload_source();
            let _ = self
                .cmd_tx
                .send(WorkerCmd::SetQueueGeneration(queue_generation));
        }
    }

    /// Current queue generation token.
    pub fn queue_generation(&self) -> u64 {
        self.control.queue_generation.load(Ordering::Acquire)
    }

    /// Seek within the active track to `target_ms`, bumping generation for an
    /// 8 ms cosine fade-out -> O(1) stale drain -> 8 ms cosine fade-in transition.
    ///
    /// Returns the new playback generation token.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn seek(&self, target_ms: u64) -> Fallible<u64> {
        let load_gen = self.control.load_generation();
        let (generation_id, cancel_seq) = self.control.bump_generation_for_seek();
        self.cmd_tx
            .send(WorkerCmd::Seek {
                target_ms,
                expected_track_key: None,
                generation_id: Some(generation_id),
                load_gen,
                cancel_seq,
                reply: None,
            })
            .map_err(|_| failures::engine_closed())?;
        Ok(generation_id)
    }

    /// Seek within `expected_track_key` to `target_ms`, refusing to seek a gaplessly
    /// stitched successor track when the decoder has already moved past `expected_track_key`.
    ///
    /// Returns [`SeekResult::TrackStitchedAhead`] without disturbing the stitched successor
    /// or bumping playback generation when `expected_track_key` is no longer active in the
    /// decoder worker so the caller can reload `expected_track_key` at `target_ms`.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn seek_ms_for_track(
        &self,
        expected_track_key: u64,
        target_ms: u64,
    ) -> Fallible<SeekResult> {
        let load_gen = self.control.load_generation();
        let Some(cancel_seq) = self
            .control
            .cancel_active_source_for_track(expected_track_key)
        else {
            return Ok(SeekResult::TrackStitchedAhead);
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.cmd_tx
            .send(WorkerCmd::Seek {
                target_ms,
                expected_track_key: Some(expected_track_key),
                generation_id: None,
                load_gen,
                cancel_seq,
                reply: Some(reply_tx),
            })
            .map_err(|_| failures::engine_closed())?;
        reply_rx.recv().map_err(|_| failures::engine_closed())
    }

    /// Splice a stall-recovery fallback stream (`Opus 160`) aligned via `actual_start_ms`.
    ///
    /// Interrupts any stalled read on the outgoing lossless source without draining
    /// the active generation's already-buffered PCM ring.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn splice_fallback(&self, request: FallbackSplice) -> Fallible {
        // Ignore stale fallbacks for tracks already superseded by a newer load or gapless promotion.
        let active_key = self.control.loading_track_key.load(Ordering::Acquire);
        if active_key != 0 && active_key != request.track_key {
            return Ok(());
        }
        let _ = self.control.cancel_active_source();
        self.cmd_tx
            .send(WorkerCmd::SpliceFallback {
                track_key: request.track_key,
                source: request.source,
                actual_start_ms: request.actual_start_ms,
                replay_gain: request.replay_gain,
                duration_ms: request.duration_ms,
            })
            .map_err(|_| failures::engine_closed())
    }

    /// Start or resume audible playback (triggers an 8 ms cosine fade-in).
    pub fn play(&self) {
        self.control.stopped.store(false, Ordering::Release);
        self.control.playing.store(true, Ordering::Release);
    }

    /// Pause playback smoothly (triggers an 8 ms cosine fade-out preserving playhead).
    pub fn pause(&self) {
        self.control.playing.store(false, Ordering::Release);
    }

    /// Stop playback, clear active/preloaded tracks, and bump generation.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn stop(&self) -> Fallible {
        self.control.playing.store(false, Ordering::Release);
        self.control.stopped.store(true, Ordering::Release);
        self.control.clock.set_state(PlaybackState::Stopped);
        let generation_id = self.control.bump_generation_for_load_track(0);
        self.cmd_tx
            .send(WorkerCmd::Stop { generation_id })
            .map_err(|_| failures::engine_closed())
    }

    /// Set normalized linear UI volume (`0.0..=1.0`); sink applies cubic `v^3` curve.
    pub fn set_volume(&self, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.control
            .volume_bits
            .store(clamped.to_bits(), Ordering::Release);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped volume * 1000.0 is bounded to 0..=1000"
        )]
        let milli = (clamped * 1_000.0).round() as u16;
        self.control.clock.set_volume_milli(milli);
    }

    /// Update ReplayGain mode (preserving current preamp setting).
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn set_replay_gain_mode(&mut self, mode: ReplayGainMode) -> Fallible {
        self.gain_config.mode = mode;
        self.cmd_tx
            .send(WorkerCmd::SetGainConfig(self.gain_config))
            .map_err(|_| failures::engine_closed())
    }

    /// Update ReplayGain mode and preamp offset in decibels together.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn set_gain_config(&mut self, config: GainConfig) -> Fallible {
        self.gain_config = config;
        self.cmd_tx
            .send(WorkerCmd::SetGainConfig(config))
            .map_err(|_| failures::engine_closed())
    }

    /// Update the target output sample rate in Hz (for live audio device switches).
    pub fn set_output_sample_rate(&self, sample_rate: u32) {
        let rate = sample_rate.max(8_000);
        self.control
            .output_sample_rate
            .store(rate, Ordering::Release);
        let _ = self.cmd_tx.send(WorkerCmd::SyncOutputSampleRate);
    }

    /// Current playback generation token.
    pub fn generation_id(&self) -> u64 {
        self.control.target_generation()
    }

    /// Shared lock-free [`PlaybackClock`].
    pub fn clock(&self) -> &Arc<PlaybackClock> {
        &self.control.clock
    }

    /// Shared lock-free control block.
    pub fn control(&self) -> Arc<SharedControl> {
        Arc::clone(&self.control)
    }

    /// Pop the next pending [`AudioEvent`] without blocking.
    pub fn poll_event(&mut self) -> Option<AudioEvent> {
        self.sink_event_rx
            .pop()
            .ok()
            .or_else(|| self.worker_event_rx.pop().ok())
    }

    /// Drain all currently queued [`AudioEvent`]s without blocking.
    pub fn drain_events(&mut self) -> Vec<AudioEvent> {
        let mut events = Vec::new();
        while let Some(ev) = self.poll_event() {
            events.push(ev);
        }
        events
    }

    /// Stop the decoder worker thread cleanly and wait for it to exit.
    pub fn shutdown(&mut self) {
        self.control.playing.store(false, Ordering::Release);
        self.control.stopped.store(true, Ordering::Release);
        let _ = self.control.bump_generation_for_load_track(0);
        let _ = self.cmd_tx.send(WorkerCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
