//! Decoder worker lifecycle commands: track loading, preloading, seeking,
//! and 0-sample gapless Track A -> Track B transitions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use timbre_client_kernel::{Level, LogValue, ReplayGain};

use crate::decode::TrackDecoder;
use crate::events::{emit, failures, log_events};
use crate::gain::compute_linear_gain;
use crate::ogg_opus::ms_to_samples;
use crate::resample::scale_frames_round;
use crate::ring::{MarkerKind, TimelineMarker};
use crate::source::{AbortToken, AudioSource};
use crate::worker::{ActiveTrack, DecoderWorker, PreloadedTrack};

const MAX_TIMED_RESIDUAL_SECS: u64 = 30;

impl DecoderWorker {
    #[expect(
        clippy::too_many_arguments,
        reason = "load command unpacks track metadata, source, replay gain, seek/origin offsets, and generation"
    )]
    pub(crate) fn cmd_load(
        &mut self,
        track_key: u64,
        source: AudioSource,
        replay_gain: ReplayGain,
        duration_ms: u64,
        start_offset_ms: u64,
        origin_ms: u64,
        generation_id: u64,
    ) {
        if self.control.target_generation.load(Ordering::Acquire) != generation_id {
            return;
        }
        self.active = None;
        self.preloaded = None;
        self.last_eof_track = None;
        self.clear_pending_out();
        self.last_emitted_stereo = [0.0, 0.0];

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.control
            .install_active_cancel(track_key, Arc::clone(&cancel_flag));

        let Some((decoder, start_out_sample, discard_out_frames)) = self.open_and_seek_decoder(
            track_key,
            source,
            start_offset_ms,
            origin_ms,
            generation_id,
            &cancel_flag,
        ) else {
            return;
        };

        let effective_duration = if duration_ms > 0 {
            duration_ms
        } else {
            decoder.duration_ms().unwrap_or(0)
        };
        let src_rate = decoder.sample_rate();
        if let Err(err) =
            self.resampler
                .reconfigure(src_rate, self.output_sample_rate, self.produced_ring_frames)
        {
            self.control.clear_active_cancel();
            self.report_decode_error(track_key, generation_id, err.code);
            self.push_abort_marker(track_key, generation_id);
            return;
        }
        self.resampler.reset(self.produced_ring_frames);

        // Publish TrackStart marker BEFORE pushing any PCM frames for this generation.
        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id,
                track_key,
                track_sample_offset: start_out_sample,
                sample_rate: self.output_sample_rate,
                duration_ms: effective_duration,
                stitched_queue_gen: None,
                kind: MarkerKind::TrackStart,
            },
            generation_id,
        );

        let linear_gain = compute_linear_gain(replay_gain, self.gain_config);
        self.active = Some(ActiveTrack {
            track_key,
            decoder,
            replay_gain,
            linear_gain,
            target_linear_gain: linear_gain,
            gain_ramp_step: 0.0,
            duration_ms: effective_duration,
            emitted_out_frames: start_out_sample,
            track_start_ring_frame: self.produced_ring_frames,
            decoder_origin_ms: origin_ms,
            generation_id,
            discard_out_frames,
            fade_in_pos: 0,
            fade_in_len: 0,
            stitched_queue_gen: None,
            cancel_flag,
        });

        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::TRACK_LOADED,
            &[
                ("track_key", track_key.log_value()),
                ("sample_rate", src_rate.log_value()),
                ("generation", generation_id.log_value()),
            ],
        );
    }

    fn open_and_seek_decoder(
        &mut self,
        track_key: u64,
        source: AudioSource,
        start_offset_ms: u64,
        origin_ms: u64,
        generation_id: u64,
        cancel_flag: &Arc<AtomicBool>,
    ) -> Option<(TrackDecoder, u64, u64)> {
        let hint = source.container_hint().map(str::to_owned);
        let token = AbortToken::with_cancel(
            self.control.load_generation_ref(),
            self.control.load_generation(),
            Arc::clone(cancel_flag),
        );
        let mut decoder = match TrackDecoder::open(source.into_abortable(token), hint.as_deref()) {
            Ok(dec) => dec,
            Err(err) => {
                if err.code != failures::SOURCE_ABORTED {
                    self.control.clear_active_cancel();
                    self.report_decode_error(track_key, generation_id, err.code);
                    self.push_abort_marker(track_key, generation_id);
                }
                return None;
            }
        };

        let origin_out = ms_to_samples(origin_ms, self.output_sample_rate);
        let seek_delta_ms = start_offset_ms.saturating_sub(origin_ms);
        if seek_delta_ms == 0 {
            return Some((decoder, origin_out, 0));
        }
        if !decoder.is_seekable() {
            // Timed server streams (`X-Timbre-Start-Ms`) are non-seekable: drop
            // container pre_skip inside the decoder first, then discard the
            // residual `start_offset_ms - origin_ms` frames at the output rate.
            let max_discard =
                MAX_TIMED_RESIDUAL_SECS.saturating_mul(u64::from(self.output_sample_rate));
            let residual = ms_to_samples(seek_delta_ms, self.output_sample_rate).min(max_discard);
            return Some((decoder, origin_out.saturating_add(residual), residual));
        }
        match decoder.seek_ms(seek_delta_ms) {
            Ok(src_sample) => {
                let landed = origin_out.saturating_add(scale_frames_round(
                    src_sample,
                    self.output_sample_rate,
                    decoder.sample_rate(),
                ));
                Some((decoder, landed, 0))
            }
            Err(err) => {
                if err.code != failures::SOURCE_ABORTED {
                    self.control.clear_active_cancel();
                    self.report_decode_error(track_key, generation_id, err.code);
                    self.push_abort_marker(track_key, generation_id);
                }
                None
            }
        }
    }

    pub(crate) fn cmd_preload_next(
        &mut self,
        track_key: u64,
        source: AudioSource,
        replay_gain: ReplayGain,
        duration_ms: u64,
        queue_generation: u64,
    ) {
        if self.control.queue_generation.load(Ordering::Acquire) != queue_generation {
            return;
        }
        self.preloaded = None;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.control
            .install_preload_cancel(Arc::clone(&cancel_flag));
        // Re-verify queue_generation after installing the cancel flag to close
        // any TOCTOU window with a concurrent `set_queue_generation`.
        if self.control.queue_generation.load(Ordering::Acquire) != queue_generation {
            return;
        }

        let hint = source.container_hint().map(str::to_owned);
        let token = AbortToken::with_cancel(
            self.control.load_generation_ref(),
            self.control.load_generation(),
            Arc::clone(&cancel_flag),
        );
        let decoder = match TrackDecoder::open(source.into_abortable(token), hint.as_deref()) {
            Ok(dec) => dec,
            Err(err) => {
                if err.code != failures::SOURCE_ABORTED {
                    emit(
                        self.logger.as_ref(),
                        Level::Warn,
                        log_events::DECODE_ERROR,
                        &[
                            ("track_key", track_key.log_value()),
                            ("code", err.code.as_str().log_value()),
                        ],
                    );
                }
                return;
            }
        };
        if self.control.queue_generation.load(Ordering::Acquire) != queue_generation {
            return;
        }
        let effective_duration = if duration_ms > 0 {
            duration_ms
        } else {
            decoder.duration_ms().unwrap_or(0)
        };
        self.preloaded = Some(PreloadedTrack {
            track_key,
            decoder,
            replay_gain,
            duration_ms: effective_duration,
            queue_generation,
            cancel_flag,
        });
        emit(
            self.logger.as_ref(),
            Level::Debug,
            log_events::TRACK_PRELOADED,
            &[
                ("track_key", track_key.log_value()),
                ("queue_gen", queue_generation.log_value()),
            ],
        );
    }

    pub(crate) fn finish_active_track(&mut self) {
        let Some(outgoing) = self.active.take() else {
            return;
        };
        let gen_id = outgoing.generation_id;
        let out_key = outgoing.track_key;
        let out_rate = outgoing.decoder.sample_rate();
        let current_queue_gen = self.control.queue_generation.load(Ordering::Acquire);

        let next = self.preloaded.take().filter(|p| {
            p.queue_generation == current_queue_gen && !p.cancel_flag.load(Ordering::Acquire)
        });

        let Some(next) = next else {
            // Clear active cancel tracking before flushing tail so any track-scoped seek
            // immediately knows the outgoing track has finished decoding.
            self.control.clear_active_cancel();
            let flushed = self.flush_resampler_into_ring(gen_id);
            self.push_end_of_track_marker(
                self.produced_ring_frames,
                gen_id,
                out_key,
                outgoing.emitted_out_frames.saturating_add(flushed),
                outgoing.duration_ms,
            );
            self.last_eof_track = Some((out_key, outgoing.duration_ms, self.produced_ring_frames));
            return;
        };

        self.stitch_preloaded_track(&outgoing, out_rate, next);
    }

    fn stitch_preloaded_track(
        &mut self,
        outgoing: &ActiveTrack,
        out_rate: u32,
        next: PreloadedTrack,
    ) {
        let gen_id = outgoing.generation_id;
        let out_key = outgoing.track_key;
        let next_rate = next.decoder.sample_rate();
        let same_rate = next_rate == out_rate;
        self.last_eof_track = None;
        // Promote cancel/track tracking to `next` up front so a track-scoped seek for
        // `outgoing` cannot touch `next` even during resampler flush backpressure.
        self.control
            .loading_track_key
            .store(next.track_key, Ordering::Release);
        self.control
            .promote_preload_cancel(next.track_key, Arc::clone(&next.cancel_flag));

        let boundary_ring_frame = if same_rate {
            // Keep the continuous resampler alive across same-rate gapless tracks.
            let boundary = self.resampler.projected_output_frame();
            let delayed_tail = boundary.saturating_sub(self.produced_ring_frames);
            self.push_end_of_track_marker(
                boundary,
                gen_id,
                out_key,
                outgoing.emitted_out_frames.saturating_add(delayed_tail),
                outgoing.duration_ms,
            );
            boundary
        } else {
            let flushed = self.flush_resampler_into_ring(gen_id);
            // Emit outgoing EndOfTrack before reconfiguring for `next` so any error
            // in `next` never drops Track A's completion boundary.
            self.push_end_of_track_marker(
                self.produced_ring_frames,
                gen_id,
                out_key,
                outgoing.emitted_out_frames.saturating_add(flushed),
                outgoing.duration_ms,
            );
            if let Err(err) = self.resampler.reconfigure(
                next_rate,
                self.output_sample_rate,
                self.produced_ring_frames,
            ) {
                self.control.clear_active_cancel();
                self.report_decode_error(next.track_key, gen_id, err.code);
                return;
            }
            emit(
                self.logger.as_ref(),
                Level::Info,
                log_events::RESAMPLER_RECONFIGURED,
                &[
                    ("in_rate", next_rate.log_value()),
                    ("out_rate", self.output_sample_rate.log_value()),
                ],
            );
            self.produced_ring_frames
        };

        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: boundary_ring_frame,
                generation_id: gen_id,
                track_key: next.track_key,
                track_sample_offset: 0,
                sample_rate: self.output_sample_rate,
                duration_ms: next.duration_ms,
                stitched_queue_gen: Some(next.queue_generation),
                kind: MarkerKind::TrackStart,
            },
            gen_id,
        );

        let linear_gain = compute_linear_gain(next.replay_gain, self.gain_config);
        self.active = Some(ActiveTrack {
            track_key: next.track_key,
            decoder: next.decoder,
            replay_gain: next.replay_gain,
            linear_gain,
            target_linear_gain: linear_gain,
            gain_ramp_step: 0.0,
            duration_ms: next.duration_ms,
            emitted_out_frames: 0,
            track_start_ring_frame: boundary_ring_frame,
            decoder_origin_ms: 0,
            generation_id: gen_id,
            discard_out_frames: 0,
            fade_in_pos: 0,
            fade_in_len: 0,
            stitched_queue_gen: Some(next.queue_generation),
            cancel_flag: next.cancel_flag,
        });

        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::TRACK_GAPLESS_STITCH,
            &[
                ("from_track", out_key.log_value()),
                ("to_track", next.track_key.log_value()),
                ("same_rate", same_rate.log_value()),
            ],
        );
    }
}
