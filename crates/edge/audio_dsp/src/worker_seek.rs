//! Seek, queue-generation cancellation, and live output sample-rate switching
//! helpers for [`DecoderWorker`].

use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;

use timbre_client_kernel::{Level, LogValue};

use crate::engine_types::SeekResult;
use crate::events::{emit, failures, log_events};
use crate::ogg_opus::ms_to_samples;
use crate::resample::{ContinuousResampler, scale_frames_round};
use crate::ring::{MarkerKind, TimelineMarker};
use crate::worker::DecoderWorker;

const PAUSED_EOF_MARGIN_MS: u64 = 250;

impl DecoderWorker {
    pub(crate) fn cmd_set_queue_generation(&mut self, new_gen: u64) {
        if self
            .preloaded
            .as_ref()
            .is_some_and(|p| p.queue_generation < new_gen)
        {
            self.preloaded = None;
        }
        if let Some(active) = &self.active
            && active.stitched_queue_gen.is_some_and(|qg| qg < new_gen)
        {
            // Cancel an already-stitched successor ONLY when the DAC has not yet
            // crossed into its start frame; an already-audible track stays intact.
            let consumed = self
                .control
                .sink_consumed_ring_frames
                .load(Ordering::SeqCst);
            if consumed < active.track_start_ring_frame {
                self.active = None;
                self.clear_pending_out();
                self.control.clear_active_cancel();
            }
        }
    }

    fn finish_idle_rate_switch(&mut self, latest_rate: u32, new_gen: u64) {
        self.resampler = ContinuousResampler::bypass(latest_rate);
        if let Some((eof_key, eof_dur, eof_frame)) = self.last_eof_track.take()
            && !self.control.stopped.load(Ordering::Acquire)
            && self
                .control
                .sink_consumed_ring_frames
                .load(Ordering::Acquire)
                < eof_frame
        {
            self.push_marker_blocking(
                TimelineMarker {
                    ring_frame_idx: self.produced_ring_frames,
                    generation_id: new_gen,
                    track_key: eof_key,
                    track_sample_offset: 0,
                    sample_rate: latest_rate,
                    duration_ms: eof_dur,
                    stitched_queue_gen: None,
                    kind: MarkerKind::EndOfTrack,
                },
                new_gen,
            );
        } else {
            self.push_abort_marker(0, new_gen);
        }
    }

    pub(crate) fn sync_output_sample_rate(&mut self) {
        let latest_rate = self.control.output_sample_rate.load(Ordering::Acquire);
        let old_rate = self.output_sample_rate;
        if latest_rate == old_rate || latest_rate < 8_000 {
            return;
        }
        self.output_sample_rate = latest_rate;

        // Always bump generation so the RT sink drains any old-rate PCM buffered
        // in the ring (including an idle track tail) rather than playing it at the
        // wrong pitch/speed on the new DAC rate.
        let new_gen = self.control.bump_generation_for_rate_switch();
        self.clear_pending_out();
        self.last_emitted_stereo = [0.0, 0.0];

        let Some(mut active) = self.active.take() else {
            self.finish_idle_rate_switch(latest_rate, new_gen);
            return;
        };

        let src_rate = active.decoder.sample_rate();
        let track_key = active.track_key;
        let duration_ms = active.duration_ms;
        // Trust the DAC clock only once the sink has actually crossed into `active`;
        // during a gapless pre-stitch window, the clock still reflects outgoing Track A.
        let sink_in_active = self.control.sink_active_generation.load(Ordering::Acquire)
            == active.generation_id
            && self
                .control
                .sink_consumed_ring_frames
                .load(Ordering::Acquire)
                >= active.track_start_ring_frame;
        let dac_pos_ms = if sink_in_active {
            self.control.clock.position_ms()
        } else {
            active.decoder_origin_ms
        };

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
                self.control.clear_active_cancel();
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
            Err(err) if err.code == failures::SOURCE_ABORTED => {
                // Keep `active` intact unless a newer load/stop superseded `new_gen`.
                if self.control.target_generation.load(Ordering::Acquire) == new_gen {
                    self.active = Some(active);
                    self.push_abort_marker(track_key, new_gen);
                }
                return;
            }
            Err(_) => scale_frames_round(active.emitted_out_frames, latest_rate, old_rate),
        };

        active.generation_id = new_gen;
        active.emitted_out_frames = actual_out_sample;
        active.track_start_ring_frame = self.produced_ring_frames;
        active.stitched_queue_gen = None;
        active.discard_out_frames = 0;
        active.fade_in_pos = 0;
        active.fade_in_len = 0;

        let marker_kind = if sink_in_active {
            MarkerKind::RateChange
        } else {
            MarkerKind::TrackStart
        };
        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id: new_gen,
                track_key,
                track_sample_offset: actual_out_sample,
                sample_rate: latest_rate,
                duration_ms,
                stitched_queue_gen: None,
                kind: marker_kind,
            },
            new_gen,
        );
        self.active = Some(active);
    }

    pub(crate) fn cmd_seek(
        &mut self,
        target_ms: u64,
        expected_track_key: Option<u64>,
        generation_id: Option<u64>,
        load_gen: u64,
        cancel_seq: u64,
        reply: Option<SyncSender<SeekResult>>,
    ) {
        if let Some(gen_id) = generation_id
            && self.control.target_generation.load(Ordering::Acquire) != gen_id
        {
            send_seek_reply(reply, SeekResult::Applied(gen_id));
            return;
        }
        if let Some(exp) = expected_track_key {
            if self.control.load_generation() != load_gen {
                send_seek_reply(reply, SeekResult::Applied(self.control.target_generation()));
                return;
            }
            if self.active.as_ref().is_none_or(|a| a.track_key != exp) {
                send_seek_reply(reply, SeekResult::TrackStitchedAhead);
                return;
            }
        }
        let Some(active) = &mut self.active else {
            let gen_id = generation_id.unwrap_or_else(|| self.control.target_generation());
            send_seek_reply(reply, SeekResult::Applied(gen_id));
            self.push_abort_marker(0, gen_id);
            return;
        };
        // Re-arm `active.cancel_flag` only when no newer cancel (such as a
        // concurrent `splice_fallback`) arrived after this seek command.
        if !self
            .control
            .try_rearm_active_cancel(cancel_seq, &active.cancel_flag)
        {
            send_seek_reply(reply, SeekResult::Applied(self.control.target_generation()));
            return;
        }

        let generation_id =
            generation_id.unwrap_or_else(|| self.control.bump_generation_for_rate_switch());
        let src_rate = active.decoder.sample_rate();
        let track_key = active.track_key;
        let duration_ms = active.duration_ms;
        let is_paused = !self.control.playing.load(Ordering::Acquire);
        let effective_target_ms = if is_paused && duration_ms > PAUSED_EOF_MARGIN_MS {
            target_ms.min(duration_ms.saturating_sub(PAUSED_EOF_MARGIN_MS))
        } else {
            target_ms
        };
        let decoder_target_ms = effective_target_ms.saturating_sub(active.decoder_origin_ms);
        let actual_src_sample = match active.decoder.seek_ms(decoder_target_ms) {
            Ok(s) => s,
            Err(err) => {
                let superseded = self.control.is_cancel_superseded(cancel_seq)
                    || self.control.target_generation.load(Ordering::Acquire) != generation_id;
                if err.code != failures::SOURCE_ABORTED || !superseded {
                    self.active = None;
                    self.clear_pending_out();
                    self.control.clear_active_cancel();
                    self.report_decode_error(track_key, generation_id, err.code);
                    self.push_abort_marker(track_key, generation_id);
                }
                send_seek_reply(reply, SeekResult::Applied(generation_id));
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

        // Reply before blocking on marker push so a parked audio sink cannot deadlock seek callers.
        send_seek_reply(reply, SeekResult::Applied(generation_id));
        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id,
                track_key,
                track_sample_offset: actual_out_sample,
                sample_rate: self.output_sample_rate,
                duration_ms,
                stitched_queue_gen: None,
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
                ("target_ms", effective_target_ms.log_value()),
                ("generation", generation_id.log_value()),
            ],
        );
    }
}

fn send_seek_reply(reply: Option<SyncSender<SeekResult>>, outcome: SeekResult) {
    if let Some(tx) = reply {
        let _ = tx.send(outcome);
    }
}
