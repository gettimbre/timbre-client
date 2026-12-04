//! Ring buffer pushing and error reporting helpers for [`DecoderWorker`].

use std::sync::atomic::Ordering;
use std::time::Duration;

use timbre_client_kernel::{FailureCode, Level, LogValue};

use crate::events::{emit, failures, log_events};
use crate::gain::apply_soft_clip;
use crate::ogg_opus::ms_to_samples;
use crate::resample::scale_frames_round;
use crate::ring::{AudioEvent, MarkerKind, STEREO_CHANNELS, TimelineMarker};
use crate::worker::DecoderWorker;

pub(crate) const RING_BACKPRESSURE_POLL: Duration = Duration::from_millis(2);

impl DecoderWorker {
    pub(crate) fn has_pending_out(&self) -> bool {
        self.pending_out_offset < (self.pending_out.len() & !1)
    }

    pub(crate) fn clear_pending_out(&mut self) {
        self.pending_out.clear();
        self.pending_out_offset = 0;
    }

    pub(crate) fn try_flush_pending_out(&mut self) -> bool {
        let gen_id = self.pending_out_gen;
        if self.shutdown
            || self.control.target_generation.load(Ordering::Acquire) != gen_id
            || self.pcm_tx.is_abandoned()
        {
            self.clear_pending_out();
            return true;
        }
        let total = self.pending_out.len() & !1;
        let avail = self.pcm_tx.slots() & !1;
        if avail == 0 {
            return false;
        }
        let count = (total - self.pending_out_offset).min(avail);
        let Some(chunk) = self
            .pending_out
            .get(self.pending_out_offset..self.pending_out_offset + count)
        else {
            self.clear_pending_out();
            return true;
        };
        if self.pcm_tx.push_entire_slice(chunk).is_ok() {
            let frames = u64::try_from(count / STEREO_CHANNELS).unwrap_or(0);
            let prev_ring = self.produced_ring_frames;
            let new_ring = prev_ring.saturating_add(frames);
            self.produced_ring_frames = new_ring;
            if let Some(active) = &mut self.active
                && active.generation_id == gen_id
            {
                // On same-rate gapless transitions, do not credit outgoing Track A's
                // delayed resampler tail frames to incoming Track B.
                let credited = new_ring
                    .saturating_sub(active.track_start_ring_frame)
                    .saturating_sub(prev_ring.saturating_sub(active.track_start_ring_frame));
                active.emitted_out_frames = active.emitted_out_frames.saturating_add(credited);
            }
            if count >= STEREO_CHANNELS
                && let (Some(&l), Some(&r)) = (chunk.get(count - 2), chunk.get(count - 1))
            {
                self.last_emitted_stereo = [l, r];
            }
            self.pending_out_offset += count;
            if self.pending_out_offset >= total {
                self.clear_pending_out();
                return true;
            }
        }
        false
    }

    pub(crate) fn push_marker_blocking(&mut self, marker: TimelineMarker, expected_gen: u64) {
        loop {
            if self.shutdown
                || self.control.target_generation.load(Ordering::Acquire) != expected_gen
                || self.marker_tx.is_abandoned()
            {
                return;
            }
            if self.marker_tx.push(marker).is_ok() {
                return;
            }
            std::thread::sleep(RING_BACKPRESSURE_POLL);
        }
    }

    pub(crate) fn push_slice_sync(&mut self, samples: &[f32], expected_gen: u64) {
        let mut offset = 0usize;
        let total = samples.len() & !1;
        while offset < total {
            if self.shutdown
                || self.control.target_generation.load(Ordering::Acquire) != expected_gen
                || self.pcm_tx.is_abandoned()
            {
                return;
            }
            let avail = self.pcm_tx.slots() & !1;
            if avail == 0 {
                std::thread::sleep(RING_BACKPRESSURE_POLL);
                continue;
            }
            let count = (total - offset).min(avail);
            let Some(chunk) = samples.get(offset..offset + count) else {
                return;
            };
            if self.pcm_tx.push_entire_slice(chunk).is_ok() {
                let frames = u64::try_from(count / STEREO_CHANNELS).unwrap_or(0);
                self.produced_ring_frames = self.produced_ring_frames.saturating_add(frames);
                if count >= STEREO_CHANNELS
                    && let (Some(&l), Some(&r)) = (chunk.get(count - 2), chunk.get(count - 1))
                {
                    self.last_emitted_stereo = [l, r];
                }
                offset += count;
            }
        }
    }

    pub(crate) fn flush_resampler_into_ring(&mut self, gen_id: u64) -> u64 {
        let mut tail = Vec::new();
        if self.resampler.flush(&mut tail).is_ok() && !tail.is_empty() {
            apply_soft_clip(&mut tail);
            let before = self.produced_ring_frames;
            self.push_slice_sync(&tail, gen_id);
            self.produced_ring_frames.saturating_sub(before)
        } else {
            0
        }
    }

    pub(crate) fn push_abort_marker(&mut self, track_key: u64, generation_id: u64) {
        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id,
                track_key,
                track_sample_offset: 0,
                sample_rate: self.output_sample_rate,
                duration_ms: 0,
                kind: MarkerKind::AbortTrack,
            },
            generation_id,
        );
    }

    pub(crate) fn sync_output_sample_rate(&mut self) {
        let latest_rate = self.control.output_sample_rate.load(Ordering::Acquire);
        let old_rate = self.output_sample_rate;
        if latest_rate == old_rate || latest_rate < 8_000 {
            return;
        }
        self.output_sample_rate = latest_rate;
        let Some(mut active) = self.active.take() else {
            return;
        };

        // Bump generation so the RT sink drains any stale old-rate PCM in O(1)
        // instead of playing it at the wrong pitch/speed on the new DAC rate.
        let new_gen = self.control.bump_generation_for_rate_switch();
        let src_rate = active.decoder.sample_rate();
        let track_key = active.track_key;
        let duration_ms = active.duration_ms;
        let dac_pos_ms = self.control.clock.position_ms();
        self.clear_pending_out();
        self.last_emitted_stereo = [0.0, 0.0];

        match self
            .resampler
            .reconfigure(src_rate, latest_rate, self.produced_ring_frames)
        {
            Ok(changed) => {
                if changed {
                    emit(
                        self.logger.as_ref(),
                        Level::Info,
                        log_events::RESAMPLER_RECONFIGURED,
                        &[
                            ("in_rate", src_rate.log_value()),
                            ("out_rate", latest_rate.log_value()),
                        ],
                    );
                }
            }
            Err(err) => {
                self.report_decode_error(track_key, new_gen, err.code);
                self.push_abort_marker(track_key, new_gen);
                return;
            }
        }
        self.resampler.reset(self.produced_ring_frames);

        let decoder_target_ms = dac_pos_ms.saturating_sub(active.decoder_origin_ms);
        let actual_out_sample = match active.decoder.seek_ms(decoder_target_ms) {
            Ok(src_sample) => ms_to_samples(active.decoder_origin_ms, latest_rate)
                .saturating_add(scale_frames_round(src_sample, latest_rate, src_rate)),
            Err(err) if err.code == failures::SOURCE_ABORTED => return,
            Err(_) => scale_frames_round(active.emitted_out_frames, latest_rate, old_rate),
        };

        active.generation_id = new_gen;
        active.emitted_out_frames = actual_out_sample;
        active.track_start_ring_frame = self.produced_ring_frames;
        active.discard_out_frames = 0;
        active.fade_in_pos = 0;
        active.fade_in_len = 0;

        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id: new_gen,
                track_key,
                track_sample_offset: actual_out_sample,
                sample_rate: latest_rate,
                duration_ms,
                kind: MarkerKind::RateChange,
            },
            new_gen,
        );
        self.active = Some(active);
    }

    pub(crate) fn cmd_seek(&mut self, target_ms: u64, generation_id: u64, cancel_seq: u64) {
        if self.control.target_generation.load(Ordering::Acquire) != generation_id {
            return;
        }
        let Some(active) = &mut self.active else {
            self.push_abort_marker(0, generation_id);
            return;
        };
        // Re-arm `active.cancel_flag` only when no newer cancel (such as a
        // concurrent `splice_fallback`) arrived after this seek command.
        if !self
            .control
            .try_rearm_active_cancel(cancel_seq, &active.cancel_flag)
        {
            return;
        }

        let src_rate = active.decoder.sample_rate();
        let track_key = active.track_key;
        let duration_ms = active.duration_ms;
        let decoder_target_ms = target_ms.saturating_sub(active.decoder_origin_ms);
        let actual_src_sample = match active.decoder.seek_ms(decoder_target_ms) {
            Ok(s) => s,
            Err(err) => {
                let superseded = self.control.is_cancel_superseded(cancel_seq)
                    || self.control.target_generation.load(Ordering::Acquire) != generation_id;
                if err.code != failures::SOURCE_ABORTED || !superseded {
                    self.active = None;
                    self.clear_pending_out();
                    self.report_decode_error(track_key, generation_id, err.code);
                    self.push_abort_marker(track_key, generation_id);
                }
                return;
            }
        };
        let actual_out_sample =
            ms_to_samples(active.decoder_origin_ms, self.output_sample_rate).saturating_add(
                scale_frames_round(actual_src_sample, self.output_sample_rate, src_rate),
            );
        active.generation_id = generation_id;
        active.emitted_out_frames = actual_out_sample;
        active.track_start_ring_frame = self.produced_ring_frames;
        active.discard_out_frames = 0;
        active.fade_in_pos = 0;
        active.fade_in_len = 0;

        self.clear_pending_out();
        self.resampler.reset(self.produced_ring_frames);
        self.last_emitted_stereo = [0.0, 0.0];

        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id,
                track_key,
                track_sample_offset: actual_out_sample,
                sample_rate: self.output_sample_rate,
                duration_ms,
                kind: MarkerKind::Seek,
            },
            generation_id,
        );

        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::SEEK_COMPLETED,
            &[
                ("track_key", track_key.log_value()),
                ("target_ms", target_ms.log_value()),
                ("generation", generation_id.log_value()),
            ],
        );
    }

    pub(crate) fn report_decode_error(
        &mut self,
        track_key: u64,
        generation_id: u64,
        code: FailureCode,
    ) {
        emit(
            self.logger.as_ref(),
            Level::Error,
            log_events::DECODE_ERROR,
            &[
                ("track_key", track_key.log_value()),
                ("generation", generation_id.log_value()),
                ("code", code.as_str().log_value()),
            ],
        );
        let _ = self.event_tx.push(AudioEvent::DecoderError {
            track_key,
            generation_id,
            code,
        });
    }
}
