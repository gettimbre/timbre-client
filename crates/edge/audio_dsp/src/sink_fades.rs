//! Real-time sink cosine fade-out helpers (generation switch, pause/swap, and
//! anti-click underrun decay).

use std::sync::atomic::Ordering;

use crate::fade::{FadeState, cosine_fade_out};
use crate::ring::STEREO_CHANNELS;
use crate::sink::{AudioSink, PendingClockUpdate};
use timbre_client_kernel::ClockAdvance;

impl AudioSink {
    pub(crate) fn flush_pending_clock_update(&mut self) {
        let Some(pending) = self.pending_clock_update else {
            return;
        };
        match pending {
            PendingClockUpdate::SetTrackAt {
                duration_ms,
                sample_rate,
                position_samples,
            } => {
                if let Some(clk_gen) =
                    self.control
                        .clock
                        .try_set_track_at(duration_ms, sample_rate, position_samples)
                {
                    self.active_clock_gen = clk_gen;
                    self.pending_clock_update = None;
                }
            }
            PendingClockUpdate::SeekMs {
                position_ms,
                extra_samples,
            } => {
                if let Some(clk_gen) = self.control.clock.try_seek_ms(position_ms) {
                    self.active_clock_gen = clk_gen;
                    self.pending_clock_update = None;
                    if extra_samples > 0
                        && self
                            .control
                            .clock
                            .try_advance_samples_for_generation(clk_gen, extra_samples)
                            == ClockAdvance::Contended
                    {
                        self.pending_clock_update = Some(PendingClockUpdate::Advance {
                            expected_gen: clk_gen,
                            samples: extra_samples,
                        });
                    }
                }
            }
            PendingClockUpdate::Advance {
                expected_gen,
                samples,
            } => {
                match self
                    .control
                    .clock
                    .try_advance_samples_for_generation(expected_gen, samples)
                {
                    ClockAdvance::Applied | ClockAdvance::Stale => {
                        self.pending_clock_update = None;
                    }
                    ClockAdvance::Contended => {}
                }
            }
        }
    }

    pub(crate) fn advance_clock_samples_wait_free(&mut self, frames: u64) {
        self.flush_pending_clock_update();
        match &mut self.pending_clock_update {
            Some(PendingClockUpdate::SetTrackAt {
                position_samples, ..
            }) => {
                *position_samples = position_samples.saturating_add(frames);
            }
            Some(PendingClockUpdate::SeekMs { extra_samples, .. }) => {
                *extra_samples = extra_samples.saturating_add(frames);
            }
            Some(PendingClockUpdate::Advance {
                expected_gen,
                samples,
            }) if *expected_gen == self.active_clock_gen => {
                *samples = samples.saturating_add(frames);
            }
            Some(PendingClockUpdate::Advance { .. }) => {
                self.pending_clock_update = None;
            }
            None => {
                if self
                    .control
                    .clock
                    .try_advance_samples_for_generation(self.active_clock_gen, frames)
                    == ClockAdvance::Contended
                {
                    self.pending_clock_update = Some(PendingClockUpdate::Advance {
                        expected_gen: self.active_clock_gen,
                        samples: frames,
                    });
                }
            }
        }
    }

    pub(crate) fn apply_clock_track_at(
        &mut self,
        duration_ms: u64,
        sample_rate: u32,
        position_samples: u64,
    ) {
        if let Some(clk_gen) =
            self.control
                .clock
                .try_set_track_at(duration_ms, sample_rate, position_samples)
        {
            self.active_clock_gen = clk_gen;
            self.pending_clock_update = None;
        } else {
            self.pending_clock_update = Some(PendingClockUpdate::SetTrackAt {
                duration_ms,
                sample_rate,
                position_samples,
            });
        }
    }

    pub(crate) fn apply_clock_seek_ms(&mut self, position_ms: u64) {
        if let Some(clk_gen) = self.control.clock.try_seek_ms(position_ms) {
            self.active_clock_gen = clk_gen;
            self.pending_clock_update = None;
        } else {
            self.pending_clock_update = Some(PendingClockUpdate::SeekMs {
                position_ms,
                extra_samples: 0,
            });
        }
    }

    pub(crate) fn start_underrun_decay(&mut self) {
        if self.last_out_stereo[0].abs() > 1e-5 || self.last_out_stereo[1].abs() > 1e-5 {
            self.underrun_decay = Some((0, self.decay_len_frames, self.last_out_stereo));
        }
    }

    pub(crate) fn render_underrun_decay(
        &mut self,
        out: &mut [f32],
        cursor: &mut usize,
        total_frames: usize,
    ) {
        let Some((mut pos, len, start_lr)) = self.underrun_decay else {
            return;
        };
        while *cursor < total_frames && pos < len {
            pos += 1;
            let gain = cosine_fade_out(pos, len);
            let l = start_lr[0] * gain;
            let r = start_lr[1] * gain;
            let base = cursor.saturating_mul(STEREO_CHANNELS);
            if let Some(slot) = out.get_mut(base) {
                *slot = l;
            }
            if let Some(slot) = out.get_mut(base + 1) {
                *slot = r;
            }
            self.last_out_stereo = [l, r];
            *cursor += 1;
        }
        if pos >= len {
            self.underrun_decay = None;
            self.last_out_stereo = [0.0, 0.0];
        } else {
            self.underrun_decay = Some((pos, len, start_lr));
        }
    }

    pub(crate) fn render_fade_out_for_gen(
        &mut self,
        out: &mut [f32],
        cursor: &mut usize,
        remaining: usize,
        fade_left: usize,
        target_gen: u64,
        target_vol: f32,
    ) {
        if self.active_pcm_sample_rate != self.output_sample_rate {
            self.start_underrun_decay();
            self.fade = FadeState::WaitingForGeneration { target_gen };
            return;
        }
        // Discard any stale older-generation markers already reached so the next
        // marker strictly bounds how many outgoing frames can be pulled before
        // crossing into `target_gen` (preventing gen-2 frames behind a gen-1
        // EndOfTrack from leaking into gen-1 fade-out).
        while let Ok(marker) = self.marker_rx.peek() {
            if marker.generation_id < target_gen
                && marker.ring_frame_idx <= self.consumed_ring_frames
            {
                let _ = self.marker_rx.pop();
            } else {
                break;
            }
        }

        let mut limit = remaining.min(fade_left);
        if let Some((next_idx, _next_gen)) = self.next_marker_frame() {
            let until = usize::try_from(next_idx.saturating_sub(self.consumed_ring_frames))
                .unwrap_or(usize::MAX);
            limit = limit.min(until);
        }
        if limit == 0 {
            self.start_underrun_decay();
            self.fade = FadeState::WaitingForGeneration { target_gen };
            return;
        }
        let start = cursor.saturating_mul(STEREO_CHANNELS);
        let end = cursor.saturating_add(limit).saturating_mul(STEREO_CHANNELS);
        let rendered = out
            .get_mut(start..end)
            .map_or(0, |dst| self.pull_and_scale(dst, target_vol, false));
        *cursor += rendered;
        if rendered < limit {
            self.start_underrun_decay();
            self.fade = FadeState::WaitingForGeneration { target_gen };
        }
    }

    pub(crate) fn render_fade_out_to_pause(
        &mut self,
        out: &mut [f32],
        cursor: &mut usize,
        total_frames: usize,
        fade_left: usize,
        target_vol: f32,
    ) -> bool {
        self.apply_due_markers(self.active_generation);
        let remaining = total_frames.saturating_sub(*cursor);
        let mut limit = remaining.min(fade_left);
        if let Some((next_idx, next_gen)) = self.next_marker_frame() {
            if next_gen > self.active_generation || next_idx <= self.consumed_ring_frames {
                let until = usize::try_from(next_idx.saturating_sub(self.consumed_ring_frames))
                    .unwrap_or(usize::MAX);
                limit = limit.min(until);
                if limit == 0 {
                    self.start_underrun_decay();
                    self.control.sink_faded_out.store(true, Ordering::Release);
                    self.fade = FadeState::Silent;
                    self.render_underrun_decay(out, cursor, total_frames);
                    return false;
                }
            } else {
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
        if rendered < limit {
            self.start_underrun_decay();
            self.control.sink_faded_out.store(true, Ordering::Release);
            self.fade = FadeState::Silent;
            self.render_underrun_decay(out, cursor, total_frames);
            return false;
        }
        true
    }
}
