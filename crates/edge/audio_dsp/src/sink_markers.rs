//! Real-time sink timeline-marker consumption, wait-free clock updates,
//! O(1) stale-generation drain, stall accounting, and click-free fades.

use std::sync::atomic::Ordering;

use timbre_client_kernel::PlaybackState;

use crate::fade::FadeState;
use crate::ring::{AudioEvent, MarkerKind, STEREO_CHANNELS, TimelineMarker, samples_to_ms};
use crate::sink::{AudioSink, TrackStage};

impl AudioSink {
    pub(crate) fn handle_control_transitions(&mut self) {
        let target_gen = self.control.target_generation.load(Ordering::Acquire);
        if self.control.stopped.load(Ordering::Acquire) {
            self.drain_for_stop(target_gen);
            return;
        }

        let desired_audible = self.desired_audible();
        if target_gen != self.active_generation {
            if self.active_pcm_sample_rate == self.output_sample_rate {
                self.fade
                    .on_generation_change(target_gen, self.fade_len_frames);
            } else {
                // Never fade out old-rate PCM on a DAC running at a new sample rate.
                if !matches!(
                    self.fade,
                    FadeState::Silent | FadeState::WaitingForGeneration { .. }
                ) {
                    self.start_underrun_decay();
                }
                self.fade = FadeState::WaitingForGeneration { target_gen };
            }
            return;
        }

        if !desired_audible {
            match self.fade {
                FadeState::Running | FadeState::FadeIn { .. } => {
                    let start_gain = self.fade.current_gain();
                    self.fade = FadeState::FadeOutToPause {
                        pos: 0,
                        len: self.fade_len_frames,
                        start_gain,
                    };
                }
                FadeState::Silent => {
                    self.control.sink_faded_out.store(true, Ordering::Release);
                    if !self.control.muted_for_swap.load(Ordering::Acquire) {
                        self.control.clock.set_state(PlaybackState::Paused);
                    }
                }
                FadeState::FadeOutToPause { .. }
                | FadeState::FadeOutForGeneration { .. }
                | FadeState::WaitingForGeneration { .. } => {}
            }
        } else if matches!(self.fade, FadeState::FadeOutToPause { .. }) {
            self.control.sink_faded_out.store(false, Ordering::Release);
            self.fade = FadeState::FadeIn {
                pos: 0,
                len: self.fade_len_frames,
            };
        }
    }

    fn drain_for_stop(&mut self, target_gen: u64) {
        if !matches!(self.fade, FadeState::Silent) {
            self.start_underrun_decay();
        }
        let avail = u64::try_from(self.pcm_rx.slots() / STEREO_CHANNELS).unwrap_or(0);
        self.discard_pcm_frames(avail);
        while self.marker_rx.pop().is_ok() {}
        self.track_stage = TrackStage::Closed;
        self.pending_clock_update = None;
        self.empty_buffer_frames = 0;
        self.stall_emitted = false;
        self.active_generation = target_gen;
        self.active_pcm_sample_rate = self.output_sample_rate;
        self.control
            .sink_active_generation
            .store(target_gen, Ordering::Release);
        self.control.sink_faded_out.store(true, Ordering::Release);
        self.fade = FadeState::Silent;
        self.control.clock.set_state(PlaybackState::Stopped);
    }

    pub(crate) fn step_waiting_for_gen(
        &mut self,
        target_gen: u64,
        desired_audible: bool,
        remaining: usize,
    ) -> bool {
        if self.drain_until_generation(target_gen) {
            if desired_audible
                && self.track_stage.is_open()
                && self.active_pcm_sample_rate == self.output_sample_rate
            {
                self.control.sink_faded_out.store(false, Ordering::Release);
                self.fade = FadeState::FadeIn {
                    pos: 0,
                    len: self.fade_len_frames,
                };
                return true;
            }
            self.control.sink_faded_out.store(true, Ordering::Release);
            self.fade = FadeState::Silent;
            if !desired_audible
                && self.track_stage.is_open()
                && !self.control.muted_for_swap.load(Ordering::Acquire)
                && !self.control.stopped.load(Ordering::Acquire)
            {
                self.control.clock.set_state(PlaybackState::Paused);
            }
            return false;
        }
        if desired_audible {
            self.record_waiting_stall(remaining, target_gen);
        }
        false
    }

    pub(crate) fn step_silent(&mut self, desired_audible: bool, remaining: usize) -> bool {
        if !desired_audible {
            self.control.sink_faded_out.store(true, Ordering::Release);
            return false;
        }
        self.apply_due_markers(self.active_generation);
        if !self.track_stage.is_open() || self.active_pcm_sample_rate != self.output_sample_rate {
            return false;
        }
        if self.pcm_rx.slots() < STEREO_CHANNELS {
            self.record_empty_buffer_frames(remaining);
            return false;
        }
        self.control.sink_faded_out.store(false, Ordering::Release);
        self.control.clock.set_state(PlaybackState::Playing);
        self.fade = FadeState::FadeIn {
            pos: 0,
            len: self.fade_len_frames,
        };
        true
    }

    pub(crate) fn record_empty_buffer_frames(&mut self, empty_frames: usize) {
        if !self.track_stage.is_open() {
            return;
        }
        self.control.clock.set_state(PlaybackState::Buffering);
        let empty_u64 = u64::try_from(empty_frames).unwrap_or(0);
        self.empty_buffer_frames = self.empty_buffer_frames.saturating_add(empty_u64);
        let grace_frames = u64::from(self.output_sample_rate) / 2; // 500 ms
        if !self.stall_emitted
            && (self.track_stage.rendered_any() || self.empty_buffer_frames >= grace_frames)
        {
            self.stall_emitted = true;
            let _ = self.event_tx.push(AudioEvent::StallDetected {
                track_key: self.active_track_key,
                generation_id: self.active_generation,
            });
        }
    }

    fn record_waiting_stall(&mut self, empty_frames: usize, target_gen: u64) {
        self.control.clock.set_state(PlaybackState::Buffering);
        let empty_u64 = u64::try_from(empty_frames).unwrap_or(0);
        self.empty_buffer_frames = self.empty_buffer_frames.saturating_add(empty_u64);
        let grace_frames = u64::from(self.output_sample_rate) / 2; // 500 ms
        if !self.stall_emitted && self.empty_buffer_frames >= grace_frames {
            self.stall_emitted = true;
            let key = self.control.loading_track_key.load(Ordering::Acquire);
            let track_key = if key != 0 { key } else { self.active_track_key };
            let _ = self.event_tx.push(AudioEvent::StallDetected {
                track_key,
                generation_id: target_gen,
            });
        }
    }

    pub(crate) fn drain_until_generation(&mut self, target_gen: u64) -> bool {
        // Acquire PCM slots first: the decoder always writes the new-generation
        // marker before its PCM frames, so any marker preceding those PCM frames
        // is guaranteed visible in `marker_rx`.
        let avail_frames = u64::try_from(self.pcm_rx.slots() / STEREO_CHANNELS).unwrap_or(0);

        while let Ok(marker) = self.marker_rx.peek() {
            if marker.generation_id < target_gen {
                let _ = self.marker_rx.pop();
            } else {
                break;
            }
        }

        if let Ok(marker) = self.marker_rx.peek() {
            let target_frame = marker.ring_frame_idx;
            let discard = target_frame
                .saturating_sub(self.consumed_ring_frames)
                .min(avail_frames);
            self.discard_pcm_frames(discard);
            if self.consumed_ring_frames >= target_frame {
                self.active_generation = target_gen;
                self.control
                    .sink_active_generation
                    .store(target_gen, Ordering::Release);
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                self.apply_due_markers(target_gen);
                return true;
            }
            return false;
        }

        // No marker for `target_gen` exists yet; all currently visible PCM frames
        // belong strictly to older generations and can be discarded in O(1).
        self.discard_pcm_frames(avail_frames);
        false
    }

    pub(crate) fn discard_pcm_frames(&mut self, frames: u64) {
        let samples = usize::try_from(frames.saturating_mul(2)).unwrap_or(usize::MAX);
        if samples == 0 {
            return;
        }
        let to_drop = samples.min(self.pcm_rx.slots()) & !1;
        if to_drop == 0 {
            return;
        }
        if let Ok(chunk) = self.pcm_rx.read_chunk(to_drop) {
            chunk.commit_all();
            self.consumed_ring_frames = self
                .consumed_ring_frames
                .saturating_add(u64::try_from(to_drop / STEREO_CHANNELS).unwrap_or(0));
            self.control
                .sink_consumed_ring_frames
                .store(self.consumed_ring_frames, Ordering::SeqCst);
        }
    }

    pub(crate) fn next_marker_frame(&self) -> Option<(u64, u64)> {
        self.marker_rx
            .peek()
            .ok()
            .map(|m| (m.ring_frame_idx, m.generation_id))
    }

    pub(crate) fn apply_due_markers(&mut self, expected_gen: u64) {
        while let Ok(marker) = self.marker_rx.peek().copied() {
            if marker.generation_id < expected_gen {
                let _ = self.marker_rx.pop();
                continue;
            }
            if marker.generation_id > expected_gen
                || marker.ring_frame_idx > self.consumed_ring_frames
            {
                break;
            }
            // Defer track-end advancement while paused so seeking to EOF while paused
            // stays paused instead of auto-advancing and unpausing the next track.
            if marker.kind == MarkerKind::EndOfTrack && !self.desired_audible() {
                break;
            }
            let _ = self.marker_rx.pop();
            self.apply_marker(marker);
        }
    }

    fn apply_track_start_marker(&mut self, marker: TimelineMarker) {
        if let Some(stitched_gen) = marker.stitched_queue_gen
            && self.control.queue_generation.load(Ordering::SeqCst) > stitched_gen
        {
            self.control
                .rejected_stitched_track_key
                .store(marker.track_key, Ordering::Release);
            self.track_stage = TrackStage::Closed;
            self.empty_buffer_frames = 0;
            self.stall_emitted = false;
            self.fade = FadeState::Silent;
            self.control.sink_faded_out.store(true, Ordering::Release);
            return;
        }
        self.active_track_key = marker.track_key;
        self.active_pcm_sample_rate = marker.sample_rate;
        self.track_stage = TrackStage::StartedBuffering;
        self.empty_buffer_frames = 0;
        self.stall_emitted = false;
        self.apply_clock_track_at(
            marker.duration_ms,
            marker.sample_rate,
            marker.track_sample_offset,
        );
        let _ = self.event_tx.push(AudioEvent::TrackStarted {
            track_key: marker.track_key,
            generation_id: marker.generation_id,
            sample_rate: marker.sample_rate,
            duration_ms: marker.duration_ms,
        });
    }

    fn apply_marker(&mut self, marker: TimelineMarker) {
        match marker.kind {
            MarkerKind::TrackStart => self.apply_track_start_marker(marker),
            MarkerKind::Seek => {
                self.active_track_key = marker.track_key;
                self.active_pcm_sample_rate = marker.sample_rate;
                self.track_stage = TrackStage::StartedBuffering;
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                let pos_ms = samples_to_ms(marker.track_sample_offset, marker.sample_rate);
                self.apply_clock_seek_ms(pos_ms);
            }
            MarkerKind::FallbackSplice => {
                self.active_track_key = marker.track_key;
                self.active_pcm_sample_rate = marker.sample_rate;
                let had_started = self.track_stage.has_started();
                if !had_started {
                    self.track_stage = TrackStage::StartedBuffering;
                }
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                let actual_start_ms = samples_to_ms(marker.track_sample_offset, marker.sample_rate);
                if had_started {
                    self.apply_clock_seek_ms(actual_start_ms);
                } else {
                    self.apply_clock_track_at(
                        marker.duration_ms,
                        marker.sample_rate,
                        marker.track_sample_offset,
                    );
                    let _ = self.event_tx.push(AudioEvent::TrackStarted {
                        track_key: marker.track_key,
                        generation_id: marker.generation_id,
                        sample_rate: marker.sample_rate,
                        duration_ms: marker.duration_ms,
                    });
                }
                let _ = self.event_tx.push(AudioEvent::FallbackSpliced {
                    track_key: marker.track_key,
                    generation_id: marker.generation_id,
                    actual_start_ms,
                });
            }
            MarkerKind::RateChange => {
                self.active_track_key = marker.track_key;
                self.active_pcm_sample_rate = marker.sample_rate;
                if !self.track_stage.is_open() {
                    self.track_stage = TrackStage::StartedBuffering;
                }
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                self.apply_clock_track_at(
                    marker.duration_ms,
                    marker.sample_rate,
                    marker.track_sample_offset,
                );
            }
            MarkerKind::AbortTrack => {
                self.track_stage = TrackStage::Closed;
                self.active_pcm_sample_rate = self.output_sample_rate;
                self.pending_clock_update = None;
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                self.fade = FadeState::Silent;
                self.control.sink_faded_out.store(true, Ordering::Release);
                self.control.clock.set_state(PlaybackState::Stopped);
            }
            MarkerKind::EndOfTrack => {
                self.track_stage = TrackStage::Closed;
                self.active_pcm_sample_rate = marker.sample_rate;
                self.empty_buffer_frames = 0;
                self.stall_emitted = false;
                let _ = self.event_tx.push(AudioEvent::TrackEnded {
                    track_key: marker.track_key,
                    generation_id: marker.generation_id,
                });
            }
        }
    }
}
