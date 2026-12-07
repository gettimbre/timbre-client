//! Stall-recovery fallback stream splicing (`Opus 160`) with tight <=15 ms
//! alignment and 20 ms cosine fade-out / fade-in dip recovery.

use std::f32::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use timbre_client_kernel::{Level, LogValue, ReplayGain};

use crate::decode::TrackDecoder;
use crate::decode_opus::ms_to_samples;
use crate::events::{emit, failures, log_events};
use crate::gain::{apply_soft_clip, compute_linear_gain};
use crate::ring::{MarkerKind, STEREO_CHANNELS, TimelineMarker, samples_to_ms};
use crate::source::{AbortToken, AudioSource};
use crate::worker::{ActiveTrack, DecoderWorker};

const SPLICE_EXACT_DRIFT_MS: u64 = 15;
const SPLICE_FADE_MS: u32 = 20;
const SPLICE_MICRO_FADE_MS: u32 = 4;

impl DecoderWorker {
    pub(crate) fn cmd_splice_fallback(
        &mut self,
        track_key: u64,
        source: AudioSource,
        actual_start_ms: u64,
        replay_gain: ReplayGain,
        duration_ms: u64,
    ) {
        // Ignore stale fallbacks for a track superseded by a newer load or gapless promotion.
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.track_key != track_key)
        {
            return;
        }
        let active_key = self.control.loading_track_key.load(Ordering::Acquire);
        if active_key != 0 && active_key != track_key {
            return;
        }
        // Take `self.active` upfront so a cancelled outgoing source can never
        // stay active and spin at 100% CPU on SOURCE_ABORTED if opening or
        // reconfiguring the fallback fails.
        let outgoing = self.active.take();
        // Always target the current `target_generation`: if `splice_fallback`
        // interrupted a stalled `cmd_seek`, `outgoing.generation_id` is still
        // the pre-seek generation while `AudioSink` awaits `target_generation`.
        let gen_id = self.control.target_generation.load(Ordering::Acquire);
        let outgoing_same_gen = outgoing.as_ref().is_some_and(|a| a.generation_id == gen_id);
        let mut tail_frames = if outgoing_same_gen {
            outgoing.as_ref().map_or(0, |a| a.emitted_out_frames)
        } else {
            0
        };

        let mut tail_buf = if outgoing_same_gen {
            self.collect_outgoing_tail(gen_id)
        } else {
            self.clear_pending_out();
            Vec::new()
        };
        let extra_tail_frames = u64::try_from(tail_buf.len() / STEREO_CHANNELS).unwrap_or(0);
        tail_frames = tail_frames.saturating_add(extra_tail_frames);
        let tail_ms = samples_to_ms(tail_frames, self.output_sample_rate);
        let drift_ms = tail_ms.abs_diff(actual_start_ms);

        let Some((decoder, cancel_flag)) = self.open_fallback_decoder(track_key, gen_id, source)
        else {
            return;
        };

        let mut discard_out_frames = 0u64;
        let fade_in_len;
        let marker_offset_frames;

        if outgoing_same_gen && drift_ms <= SPLICE_EXACT_DRIFT_MS {
            let micro_frames = fade_frames(self.output_sample_rate, SPLICE_MICRO_FADE_MS);
            self.emit_fade_out_tail(&mut tail_buf, micro_frames, gen_id);
            fade_in_len = micro_frames;
            if tail_ms > actual_start_ms {
                discard_out_frames =
                    ms_to_samples(tail_ms - actual_start_ms, self.output_sample_rate);
            }
            marker_offset_frames =
                ms_to_samples(actual_start_ms.max(tail_ms), self.output_sample_rate);
        } else {
            let dip_frames = fade_frames(self.output_sample_rate, SPLICE_FADE_MS);
            self.emit_fade_out_tail(&mut tail_buf, dip_frames, gen_id);
            fade_in_len = dip_frames;
            marker_offset_frames = ms_to_samples(actual_start_ms, self.output_sample_rate);
        }

        let effective_duration = if duration_ms > 0 {
            duration_ms
        } else {
            decoder.duration_ms().unwrap_or(0)
        };

        self.push_marker_blocking(
            TimelineMarker {
                ring_frame_idx: self.produced_ring_frames,
                generation_id: gen_id,
                track_key,
                track_sample_offset: marker_offset_frames,
                sample_rate: self.output_sample_rate,
                duration_ms: effective_duration,
                stitched_queue_gen: None,
                kind: MarkerKind::FallbackSplice,
            },
            gen_id,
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
            emitted_out_frames: marker_offset_frames,
            track_start_ring_frame: self.produced_ring_frames,
            decoder_origin_ms: actual_start_ms,
            generation_id: gen_id,
            discard_out_frames,
            fade_in_pos: 0,
            fade_in_len,
            stitched_queue_gen: None,
            cancel_flag,
        });

        emit(
            self.logger.as_ref(),
            Level::Warn,
            log_events::FALLBACK_SPLICED,
            &[
                ("track_key", track_key.log_value()),
                ("actual_start_ms", actual_start_ms.log_value()),
                ("drift_ms", drift_ms.log_value()),
            ],
        );
    }

    fn open_fallback_decoder(
        &mut self,
        track_key: u64,
        gen_id: u64,
        source: AudioSource,
    ) -> Option<(TrackDecoder, Arc<AtomicBool>)> {
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.control
            .install_active_cancel(track_key, Arc::clone(&cancel_flag));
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
                    self.control.clear_active_cancel();
                    self.report_decode_error(track_key, gen_id, err.code);
                    self.push_abort_marker(track_key, gen_id);
                }
                return None;
            }
        };
        let fb_rate = decoder.sample_rate();
        if let Err(err) =
            self.resampler
                .reconfigure(fb_rate, self.output_sample_rate, self.produced_ring_frames)
        {
            self.control.clear_active_cancel();
            self.report_decode_error(track_key, gen_id, err.code);
            self.push_abort_marker(track_key, gen_id);
            return None;
        }
        self.resampler.reset(self.produced_ring_frames);
        Some((decoder, cancel_flag))
    }

    fn collect_outgoing_tail(&mut self, gen_id: u64) -> Vec<f32> {
        // Account already-decoded `pending_out` and resampler tail frames BEFORE
        // computing `tail_ms`/`drift_ms` so tight <=15 ms alignment is exact.
        let mut tail_buf = Vec::new();
        if self.pending_out_gen == gen_id && self.has_pending_out() {
            let total = self.pending_out.len() & !1;
            if let Some(rem) = self.pending_out.get(self.pending_out_offset..total) {
                tail_buf.extend_from_slice(rem);
            }
        }
        self.clear_pending_out();
        let mut flushed = Vec::new();
        let _ = self.resampler.flush(&mut flushed);
        apply_soft_clip(&mut flushed);
        tail_buf.extend_from_slice(&flushed);
        tail_buf
    }

    fn emit_fade_out_tail(&mut self, buf: &mut Vec<f32>, fade_len: usize, gen_id: u64) {
        let flushed_frames = buf.len() / STEREO_CHANNELS;
        if flushed_frames >= fade_len {
            let fade_start = (flushed_frames - fade_len).saturating_mul(STEREO_CHANNELS);
            if let Some(tail) = buf.get_mut(fade_start..) {
                apply_cosine_fade_out_slice(tail);
            }
        } else {
            // Smoothly decay from the last emitted stereo frame to silence so
            // even an abrupt mid-waveform network stall transitions click-free.
            let last = if flushed_frames > 0 {
                let idx = (flushed_frames - 1).saturating_mul(STEREO_CHANNELS);
                [
                    buf.get(idx).copied().unwrap_or(0.0),
                    buf.get(idx + 1).copied().unwrap_or(0.0),
                ]
            } else {
                self.last_emitted_stereo
            };
            let need = fade_len - flushed_frames;
            buf.reserve(need.saturating_mul(STEREO_CHANNELS));
            for _ in 0..need {
                buf.push(last[0]);
                buf.push(last[1]);
            }
            apply_cosine_fade_out_slice(buf);
        }

        self.push_slice_sync(buf, gen_id);
        self.last_emitted_stereo = [0.0, 0.0];
    }
}

fn fade_frames(sample_rate: u32, ms: u32) -> usize {
    let frames = (u64::from(sample_rate) * u64::from(ms)) / 1_000;
    usize::try_from(frames).unwrap_or(960).max(1)
}

fn apply_cosine_fade_out_slice(stereo: &mut [f32]) {
    let frames = stereo.len() / STEREO_CHANNELS;
    if frames == 0 {
        return;
    }
    for (idx, pair) in stereo
        .as_chunks_mut::<STEREO_CHANNELS>()
        .0
        .iter_mut()
        .enumerate()
    {
        let t = ratio_f32(idx + 1, frames);
        let gain = f32::midpoint(1.0, (PI * t).cos());
        for s in pair {
            *s *= gain;
        }
    }
}

pub(crate) fn apply_cosine_fade_in_progress(stereo: &mut [f32], pos: &mut usize, len: usize) {
    if len == 0 {
        return;
    }
    for pair in stereo.as_chunks_mut::<STEREO_CHANNELS>().0 {
        if *pos >= len {
            break;
        }
        *pos += 1;
        let t = ratio_f32(*pos, len);
        let gain = 0.5 * (1.0 - (PI * t).cos());
        for s in pair {
            *s *= gain;
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "splice fade frame counts are small (< 10_000) and fit exactly in f32 mantissa"
)]
#[inline]
fn ratio_f32(pos: usize, len: usize) -> f32 {
    (pos as f32) / (len as f32)
}
