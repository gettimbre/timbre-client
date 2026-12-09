//! Real-time-safe lock-free audio sink implementing `timbre_client_kernel::AudioDsp`.
//!
//! Strict real-time invariant inside [`AudioDsp::render_pcm`]: zero heap
//! allocations, zero mutexes or rwlocks, zero syscalls/I/O, and zero panics.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use rtrb::{Consumer, Producer};
use timbre_client_kernel::{AudioDsp, PlaybackClock, PlaybackState};

use crate::fade::{
    FadeState, decay_frames_for_rate, fade_frames_for_rate, vol_step_for_rate, volume_curve,
};
use crate::ring::{AudioEvent, STEREO_CHANNELS, SharedControl, TimelineMarker};

#[derive(Clone, Copy)]
pub(crate) enum PendingClockUpdate {
    SetTrackAt {
        duration_ms: u64,
        sample_rate: u32,
        position_samples: u64,
    },
    SeekMs {
        position_ms: u64,
        extra_samples: u64,
    },
    Advance {
        expected_gen: u64,
        samples: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackStage {
    Closed,
    StartedBuffering,
    PlayingAudio,
}

impl TrackStage {
    pub(crate) const fn is_open(self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub(crate) const fn has_started(self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub(crate) const fn rendered_any(self) -> bool {
        matches!(self, Self::PlayingAudio)
    }
}

/// Real-time audio pull sink called directly from OS audio callbacks
/// (`cpal` on desktop, `AVAudioEngine`/`Oboe` on mobile).
pub struct AudioSink {
    pub(crate) pcm_rx: Consumer<f32>,
    pub(crate) marker_rx: Consumer<TimelineMarker>,
    pub(crate) event_tx: Producer<AudioEvent>,
    pub(crate) control: Arc<SharedControl>,
    pub(crate) output_sample_rate: u32,
    pub(crate) active_pcm_sample_rate: u32,
    pub(crate) fade_len_frames: usize,
    vol_step_per_frame: f32,
    current_vol_gain: f32,
    pub(crate) fade: FadeState,
    pub(crate) decay_len_frames: usize,
    pub(crate) last_out_stereo: [f32; STEREO_CHANNELS],
    pub(crate) underrun_decay: Option<(usize, usize, [f32; STEREO_CHANNELS])>,
    pub(crate) consumed_ring_frames: u64,
    pub(crate) active_generation: u64,
    pub(crate) active_track_key: u64,
    pub(crate) active_clock_gen: u64,
    pub(crate) pending_clock_update: Option<PendingClockUpdate>,
    pub(crate) track_stage: TrackStage,
    pub(crate) empty_buffer_frames: u64,
    pub(crate) stall_emitted: bool,
}

impl AudioSink {
    pub(crate) fn new(
        pcm_rx: Consumer<f32>,
        marker_rx: Consumer<TimelineMarker>,
        event_tx: Producer<AudioEvent>,
        control: Arc<SharedControl>,
        output_sample_rate: u32,
    ) -> Self {
        let rate = output_sample_rate.max(8_000);
        let init_vol = volume_curve(f32::from_bits(control.volume_bits.load(Ordering::Acquire)));
        let active_gen = control.target_generation.load(Ordering::Acquire);
        let clock_gen = control.clock.generation_id();
        Self {
            pcm_rx,
            marker_rx,
            event_tx,
            control,
            output_sample_rate: rate,
            active_pcm_sample_rate: rate,
            fade_len_frames: fade_frames_for_rate(rate),
            vol_step_per_frame: vol_step_for_rate(rate),
            current_vol_gain: init_vol,
            fade: FadeState::Silent,
            decay_len_frames: decay_frames_for_rate(rate),
            last_out_stereo: [0.0, 0.0],
            underrun_decay: None,
            consumed_ring_frames: 0,
            active_generation: active_gen,
            active_track_key: 0,
            active_clock_gen: clock_gen,
            pending_clock_update: None,
            track_stage: TrackStage::Closed,
            empty_buffer_frames: 0,
            stall_emitted: false,
        }
    }

    /// Shared lock-free control handle (used by OS drivers for device-swap fades).
    pub fn control(&self) -> Arc<SharedControl> {
        Arc::clone(&self.control)
    }

    /// Reference to the shared lock-free [`PlaybackClock`].
    pub fn clock(&self) -> &Arc<PlaybackClock> {
        &self.control.clock
    }

    /// Currently configured sink output sample rate in Hz.
    pub const fn output_sample_rate(&self) -> u32 {
        self.output_sample_rate
    }

    /// Update the output sample rate (for example after switching desktop DACs).
    ///
    /// Also updates [`SharedControl::output_sample_rate`] so the decoder thread
    /// reconfigures its continuous resampler to match.
    pub fn set_output_sample_rate(&mut self, sample_rate: u32) {
        let rate = sample_rate.max(8_000);
        self.apply_local_sample_rate(rate);
        self.control
            .output_sample_rate
            .store(rate, Ordering::Release);
    }

    fn apply_local_sample_rate(&mut self, rate: u32) {
        self.output_sample_rate = rate;
        self.fade_len_frames = fade_frames_for_rate(rate);
        self.decay_len_frames = decay_frames_for_rate(rate);
        self.vol_step_per_frame = vol_step_for_rate(rate);
    }

    /// Number of stereo frames currently buffered in the lock-free PCM ring.
    pub fn buffered_frames(&self) -> usize {
        self.pcm_rx.slots() / STEREO_CHANNELS
    }

    /// Total stereo frames consumed or drained from the PCM ring.
    pub const fn consumed_ring_frames(&self) -> u64 {
        self.consumed_ring_frames
    }

    /// Current generation active at the sink output.
    pub const fn active_generation(&self) -> u64 {
        self.active_generation
    }

    /// Active track key at the DAC boundary.
    pub const fn active_track_key(&self) -> u64 {
        self.active_track_key
    }

    pub(crate) fn desired_audible(&self) -> bool {
        self.control.playing.load(Ordering::Acquire)
            && !self.control.muted_for_swap.load(Ordering::Acquire)
            && !self.control.stopped.load(Ordering::Acquire)
    }

    pub(crate) fn pull_and_scale(
        &mut self,
        dst_frames: &mut [f32],
        target_vol_gain: f32,
        advance_clock: bool,
    ) -> usize {
        let req_frames = dst_frames.len() / STEREO_CHANNELS;
        let to_read = req_frames.min(self.pcm_rx.slots() / STEREO_CHANNELS);
        if to_read == 0 {
            return 0;
        }
        let Ok(chunk) = self
            .pcm_rx
            .read_chunk(to_read.saturating_mul(STEREO_CHANNELS))
        else {
            return 0;
        };
        let (first, second) = chunk.as_slices();
        let mut frame_idx = 0usize;
        let step = self.vol_step_per_frame;
        for part in [first, second] {
            for &[l, r] in part.as_chunks::<STEREO_CHANNELS>().0 {
                let (fade_gain, finished_pause) = self.fade.step();
                if finished_pause {
                    self.control.sink_faded_out.store(true, Ordering::Release);
                }
                let vol_gain = step_volume_gain(&mut self.current_vol_gain, step, target_vol_gain);
                let gain = fade_gain * vol_gain;
                let out_l = l * gain;
                let out_r = r * gain;
                let base = frame_idx.saturating_mul(STEREO_CHANNELS);
                if let Some(slot) = dst_frames.get_mut(base) {
                    *slot = out_l;
                }
                if let Some(slot) = dst_frames.get_mut(base + 1) {
                    *slot = out_r;
                }
                self.last_out_stereo = [out_l, out_r];
                frame_idx += 1;
            }
        }
        chunk.commit_all();
        let consumed_u64 = u64::try_from(frame_idx).unwrap_or(0);
        self.consumed_ring_frames = self.consumed_ring_frames.saturating_add(consumed_u64);
        self.control
            .sink_consumed_ring_frames
            .store(self.consumed_ring_frames, Ordering::SeqCst);
        if advance_clock && self.track_stage.is_open() && consumed_u64 > 0 {
            self.track_stage = TrackStage::PlayingAudio;
            self.empty_buffer_frames = 0;
            self.stall_emitted = false;
            self.advance_clock_samples_wait_free(consumed_u64);
        }
        frame_idx
    }

    fn render_running_segment(
        &mut self,
        out: &mut [f32],
        cursor: &mut usize,
        remaining: usize,
        target_vol: f32,
    ) -> bool {
        self.apply_due_markers(self.active_generation);
        if !self.track_stage.is_open() || self.active_pcm_sample_rate != self.output_sample_rate {
            self.start_underrun_decay();
            self.fade = FadeState::Silent;
            self.control.sink_faded_out.store(true, Ordering::Release);
            return false;
        }
        let mut limit = remaining;
        if let Some((next_idx, next_gen)) = self.next_marker_frame() {
            if next_gen > self.active_generation {
                let until = usize::try_from(next_idx.saturating_sub(self.consumed_ring_frames))
                    .unwrap_or(usize::MAX);
                limit = limit.min(until);
                if limit == 0 {
                    self.fade = FadeState::WaitingForGeneration {
                        target_gen: next_gen,
                    };
                    return true;
                }
            } else if next_idx > self.consumed_ring_frames {
                let until =
                    usize::try_from(next_idx - self.consumed_ring_frames).unwrap_or(usize::MAX);
                limit = limit.min(until);
            }
        }
        let start = cursor.saturating_mul(STEREO_CHANNELS);
        let end = cursor.saturating_add(limit).saturating_mul(STEREO_CHANNELS);
        let rendered = out
            .get_mut(start..end)
            .map_or(0, |dst| self.pull_and_scale(dst, target_vol, true));
        *cursor += rendered;
        self.apply_due_markers(self.active_generation);

        if rendered > 0 && self.track_stage.is_open() {
            self.control.clock.set_state(PlaybackState::Playing);
        }
        if rendered < limit {
            if self.track_stage.is_open() {
                self.record_empty_buffer_frames(limit - rendered);
                self.start_underrun_decay();
                self.fade = FadeState::Silent;
            } else {
                self.start_underrun_decay();
                self.fade = FadeState::Silent;
                self.control.sink_faded_out.store(true, Ordering::Release);
            }
            return false;
        }
        true
    }
}

impl AudioDsp for AudioSink {
    fn render_pcm(&mut self, out: &mut [f32]) -> usize {
        out.fill(0.0);
        let total_frames = out.len() / STEREO_CHANNELS;
        if total_frames == 0 {
            return 0;
        }
        let latest_rate = self.control.output_sample_rate.load(Ordering::Acquire);
        if latest_rate != self.output_sample_rate && latest_rate >= 8_000 {
            self.apply_local_sample_rate(latest_rate);
        }
        self.flush_pending_clock_update();
        self.handle_control_transitions();
        let target_vol = volume_curve(f32::from_bits(
            self.control.volume_bits.load(Ordering::Relaxed),
        ));
        let desired_audible = self.desired_audible();

        let mut cursor = 0usize;
        if self.underrun_decay.is_some() {
            self.render_underrun_decay(out, &mut cursor, total_frames);
            if self.underrun_decay.is_some() {
                return total_frames;
            }
        }
        while cursor < total_frames {
            let remaining = total_frames - cursor;
            match self.fade {
                FadeState::WaitingForGeneration { target_gen } => {
                    if !self.step_waiting_for_gen(target_gen, desired_audible, remaining) {
                        break;
                    }
                }
                FadeState::Silent => {
                    if !self.step_silent(desired_audible, remaining) {
                        break;
                    }
                }
                FadeState::FadeOutForGeneration {
                    pos,
                    len,
                    target_gen,
                    ..
                } => {
                    self.render_fade_out_for_gen(
                        out,
                        &mut cursor,
                        remaining,
                        len.saturating_sub(pos),
                        target_gen,
                        target_vol,
                    );
                    if self.underrun_decay.is_some() {
                        self.render_underrun_decay(out, &mut cursor, total_frames);
                        if self.underrun_decay.is_some() {
                            break;
                        }
                    }
                }
                FadeState::FadeOutToPause { pos, len, .. } => {
                    if !self.render_fade_out_to_pause(
                        out,
                        &mut cursor,
                        total_frames,
                        len.saturating_sub(pos),
                        target_vol,
                    ) {
                        break;
                    }
                }
                FadeState::FadeIn { .. } | FadeState::Running => {
                    if !self.render_running_segment(out, &mut cursor, remaining, target_vol) {
                        self.render_underrun_decay(out, &mut cursor, total_frames);
                        break;
                    }
                }
            }
        }
        total_frames
    }

    fn set_generation(&mut self, generation_id: u64) {
        self.control
            .target_generation
            .store(generation_id, Ordering::Release);
        self.handle_control_transitions();
    }
}

#[inline]
fn step_volume_gain(current: &mut f32, step: f32, target: f32) -> f32 {
    let diff = target - *current;
    if diff.abs() <= step {
        *current = target;
    } else {
        *current += step.copysign(diff);
    }
    *current
}
