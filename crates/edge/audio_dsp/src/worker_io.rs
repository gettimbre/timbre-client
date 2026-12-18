//! Ring buffer pushing and error reporting helpers for [`DecoderWorker`].

use std::sync::atomic::Ordering;
use std::time::Duration;

use timbre_client_kernel::{ClientFailure, Level, LogValue};

use crate::events::{emit, log_events};
use crate::gain::apply_soft_clip;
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
        if let Some(active) = &self.active
            && active.stitched_queue_gen.is_some()
            && self
                .control
                .rejected_stitched_track_key
                .load(Ordering::Acquire)
                == active.track_key
        {
            self.active = None;
            self.clear_pending_out();
            self.control.clear_active_cancel();
            return true;
        }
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

    /// Drop the active track after a decoding error.
    pub(crate) fn abort_active_track(&mut self, failure: &ClientFailure) {
        let Some(active) = self.active.take() else {
            return;
        };
        let (track_key, gen_id) = (active.track_key, active.generation_id);
        self.report_decode_error(track_key, gen_id, failure);
        self.clear_pending_out();
        self.control.clear_active_cancel();
        self.fill_ring_up_to(active.track_start_ring_frame, gen_id);
        self.push_abort_marker(track_key, gen_id);
    }

    /// A stitched track starts where the resampler will have put the delayed
    /// tail of the track before it. Without that tail in the ring the sink
    /// never reaches the markers there, nor any marker behind them.
    fn fill_ring_up_to(&mut self, ring_frame: u64, gen_id: u64) {
        if self.produced_ring_frames >= ring_frame {
            return;
        }
        self.flush_resampler_into_ring(gen_id);
        let missing = ring_frame.saturating_sub(self.produced_ring_frames);
        let samples = usize::try_from(missing)
            .unwrap_or(0)
            .saturating_mul(STEREO_CHANNELS);
        self.push_slice_sync(&vec![0.0; samples], gen_id);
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
                stitched_queue_gen: None,
                kind: MarkerKind::AbortTrack,
            },
            generation_id,
        );
    }

    pub(crate) fn push_end_of_track_marker(
        &mut self,
        ring_frame_idx: u64,
        generation_id: u64,
        track_key: u64,
        track_sample_offset: u64,
        duration_ms: u64,
    ) {
        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx,
                generation_id,
                track_key,
                track_sample_offset,
                sample_rate: self.output_sample_rate,
                duration_ms,
                stitched_queue_gen: None,
                kind: MarkerKind::EndOfTrack,
            },
            generation_id,
        );
    }

    pub(crate) fn report_decode_error(
        &mut self,
        track_key: u64,
        generation_id: u64,
        failure: &ClientFailure,
    ) {
        emit(
            self.logger.as_ref(),
            Level::Error,
            log_events::DECODE_ERROR,
            &[
                ("track_key", track_key.log_value()),
                ("generation", generation_id.log_value()),
                ("code", failure.code.as_str().log_value()),
                ("message", failure.public_message.as_str().log_value()),
                (
                    "detail",
                    failure.detail.as_deref().unwrap_or("").log_value(),
                ),
            ],
        );
        let _ = self.event_tx.push(AudioEvent::DecoderError {
            track_key,
            generation_id,
            code: failure.code,
        });
    }
}
