//! Symphonia 0.6 track decoder for FLAC, ALAC, WAV/AIFF PCM, MP3, AAC, and
//! Ogg Vorbis with gapless delay/padding trimming and accurate seeking.

use std::io::ErrorKind;

use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{TimeBase, Timestamp};
use timbre_client_kernel::Fallible;

use crate::channels::validate_audio_params;
use crate::events::failures;
use crate::source::{AbortableSource, is_source_aborted};
use crate::symphonia_seek::{
    compute_kept_window, dur_to_samples, map_sym_probe_err, normalize_container_hint,
    seek_symphonia_format,
};

const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 64;
const MAX_CONSECUTIVE_EMPTY_PACKETS: u32 = 64;
const MAX_SKIPPED_OTHER_TRACK_PACKETS: u32 = 1024;
const MAX_PACKETS_PER_READ: u32 = 16_384;
const MAX_PACKET_DATA_BYTES: usize = 4 * 1024 * 1024;
const MAX_DECODED_FRAMES: usize = 262_144;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VorbisPrimeState {
    NotVorbis,
    Ready,
    PostResetPrime,
}

/// Streaming Symphonia track decoder with gapless trim and seek support.
pub(crate) struct SymphoniaTrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    sample_rate: u32,
    channels: u8,
    channel_layout: Channels,
    total_samples: Option<u64>,
    time_base: Option<TimeBase>,
    start_ts: Timestamp,
    vorbis_state: VorbisPrimeState,
    decoder_trims_internally: bool,
    delay_remaining: u64,
    emitted_samples: u64,
    cap_total_samples: Option<u64>,
    discard_remaining: u64,
    consecutive_errors: u32,
    eof: bool,
    scratch: Vec<f32>,
}

impl SymphoniaTrackDecoder {
    /// Probe `source` and construct a ready-to-decode Symphonia track decoder.
    pub(crate) fn open(source: AbortableSource, container_hint: Option<&str>) -> Fallible<Self> {
        let mss = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        if let Some(ext) = container_hint.and_then(normalize_container_hint) {
            hint.with_extension(ext);
        }

        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_sym_probe_err)?;

        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| failures::unsupported("container has no audio track"))?
            .clone();
        let params = track
            .codec_params
            .as_ref()
            .and_then(|cp| cp.audio())
            .ok_or_else(|| failures::unsupported("default track is not audio"))?
            .clone();

        let sample_rate = params
            .sample_rate
            .ok_or_else(|| failures::decode_failed("audio track missing sample rate"))?;
        let channel_layout = params
            .channels
            .clone()
            .ok_or_else(|| failures::decode_failed("audio track missing channel layout"))?;
        let raw_channels = channel_layout.count();
        let channels = u8::try_from(raw_channels)
            .map_err(|_| failures::unsupported("audio track channel count exceeds u8"))?;
        validate_audio_params(sample_rate, channels)?;

        let vorbis_state = if params.codec == CODEC_ID_VORBIS {
            VorbisPrimeState::Ready
        } else {
            VorbisPrimeState::NotVorbis
        };
        let decoder_trims_internally = matches!(
            params.codec,
            CODEC_ID_MP1 | CODEC_ID_MP2 | CODEC_ID_MP3 | CODEC_ID_VORBIS
        );
        let delay_remaining = if decoder_trims_internally {
            0
        } else {
            u64::from(track.delay.unwrap_or(0))
        };
        let cap_total_samples = if !decoder_trims_internally && track.padding.is_some() {
            track.num_frames
        } else {
            None
        };

        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default().gapless(true))
            .map_err(|e| failures::unsupported(format!("unsupported audio codec: {e}")))?;

        Ok(Self {
            format,
            decoder,
            track_id: track.id,
            sample_rate,
            channels,
            channel_layout,
            total_samples: track.num_frames,
            time_base: track.time_base,
            start_ts: track.start_ts,
            vorbis_state,
            decoder_trims_internally,
            delay_remaining,
            emitted_samples: 0,
            cap_total_samples,
            discard_remaining: 0,
            consecutive_errors: 0,
            eof: false,
            scratch: Vec::new(),
        })
    }

    pub(crate) const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub(crate) const fn channels(&self) -> u8 {
        self.channels
    }

    pub(crate) const fn channel_layout(&self) -> &Channels {
        &self.channel_layout
    }

    pub(crate) const fn total_samples(&self) -> Option<u64> {
        self.total_samples
    }

    /// Seek to `target_ms`, returning `actual_start_sample` in source-rate frames.
    pub(crate) fn seek_ms(&mut self, target_ms: u64) -> Fallible<u64> {
        let is_vorbis = self.vorbis_state != VorbisPrimeState::NotVorbis;
        let outcome = seek_symphonia_format(
            self.format.as_mut(),
            self.track_id,
            self.sample_rate,
            self.total_samples,
            self.time_base,
            self.start_ts,
            self.decoder_trims_internally,
            is_vorbis,
            target_ms,
        )?;
        if !outcome.eof {
            self.decoder.reset();
        }
        self.delay_remaining = outcome.delay_remaining;
        self.discard_remaining = outcome.discard_remaining;
        if is_vorbis {
            self.vorbis_state = if outcome.eof {
                VorbisPrimeState::Ready
            } else {
                VorbisPrimeState::PostResetPrime
            };
        }
        self.emitted_samples = outcome.actual_start_sample;
        self.consecutive_errors = 0;
        self.eof = outcome.eof;
        Ok(outcome.actual_start_sample)
    }

    /// Decode the next interleaved PCM block into `out`.
    pub(crate) fn read_next_pcm(&mut self, out: &mut Vec<f32>) -> Fallible<bool> {
        out.clear();
        if self.eof {
            return Ok(false);
        }
        let mut consecutive_empty = 0u32;
        let mut step_packets = 0u32;

        while out.is_empty() {
            step_packets += 1;
            if step_packets > MAX_PACKETS_PER_READ {
                return Err(failures::decode_failed(
                    "exceeded packet budget while reading",
                ));
            }
            let Some(packet) = self.next_track_packet()? else {
                self.eof = true;
                return Ok(false);
            };
            if !self.decode_packet(&packet, out, &mut consecutive_empty)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn decode_packet(
        &mut self,
        packet: &symphonia::core::packet::Packet,
        out: &mut Vec<f32>,
        consecutive_empty: &mut u32,
    ) -> Fallible<bool> {
        let expected_ch = usize::from(self.channels);
        let pkt_trim_start = if self.decoder_trims_internally {
            0
        } else {
            dur_to_samples(packet.trim_start, self.time_base, self.sample_rate)
        };
        let pkt_trim_end = if self.decoder_trims_internally {
            0
        } else {
            dur_to_samples(packet.trim_end, self.time_base, self.sample_rate)
        };

        match self.decoder.decode(packet) {
            Ok(buf) => {
                if buf.spec().channels().count() != expected_ch {
                    return Err(failures::decode_failed("mid-stream channel layout change"));
                }
                if buf.spec().rate() != self.sample_rate {
                    return Err(failures::decode_failed("mid-stream sample rate change"));
                }
                let decoded_frames = buf.frames();
                if decoded_frames > MAX_DECODED_FRAMES {
                    return Err(failures::decode_failed("decoded audio frame exceeds cap"));
                }
                if decoded_frames == 0 {
                    if self.vorbis_state == VorbisPrimeState::PostResetPrime {
                        self.vorbis_state = VorbisPrimeState::Ready;
                        let prime_dur =
                            dur_to_samples(packet.dur, self.time_base, self.sample_rate);
                        self.discard_remaining = self.discard_remaining.saturating_sub(prime_dur);
                        return Ok(true);
                    }
                    *consecutive_empty += 1;
                    if *consecutive_empty >= MAX_CONSECUTIVE_EMPTY_PACKETS {
                        return Err(failures::decode_failed(
                            "too many consecutive empty audio packets",
                        ));
                    }
                    return Ok(true);
                }
                if self.vorbis_state == VorbisPrimeState::PostResetPrime {
                    self.vorbis_state = VorbisPrimeState::Ready;
                }
                self.consecutive_errors = 0;
                *consecutive_empty = 0;

                let (start_frame, end_frame) = compute_kept_window(
                    decoded_frames,
                    pkt_trim_start,
                    pkt_trim_end,
                    &mut self.delay_remaining,
                    &mut self.discard_remaining,
                    self.cap_total_samples,
                    self.emitted_samples,
                    &mut self.eof,
                );
                if end_frame <= start_frame {
                    return Ok(!self.eof);
                }

                self.scratch.clear();
                buf.copy_to_vec_interleaved(&mut self.scratch);
                if let Some(kept) = self
                    .scratch
                    .get(start_frame * expected_ch..end_frame * expected_ch)
                    && !kept.is_empty()
                {
                    out.extend_from_slice(kept);
                    self.emitted_samples = self
                        .emitted_samples
                        .saturating_add(u64::try_from(end_frame - start_frame).unwrap_or(0));
                }
                Ok(true)
            }
            Err(SymError::DecodeError(_)) => {
                self.bump_error_budget("exceeded consecutive decode error cap")?;
                Ok(true)
            }
            Err(SymError::ResetRequired) => {
                self.decoder.reset();
                self.bump_error_budget("repeated decoder resets")?;
                Ok(true)
            }
            Err(SymError::IoError(err))
                if is_source_aborted(&err) || err.kind() == ErrorKind::Interrupted =>
            {
                Err(failures::source_aborted())
            }
            Err(SymError::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => {
                self.eof = true;
                Ok(false)
            }
            Err(err) => Err(failures::decode_failed(format!("decode error: {err}"))),
        }
    }

    fn next_track_packet(&mut self) -> Fallible<Option<symphonia::core::packet::Packet>> {
        let mut skipped_other = 0u32;
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => return Ok(None),
                Err(SymError::IoError(err))
                    if is_source_aborted(&err) || err.kind() == ErrorKind::Interrupted =>
                {
                    return Err(failures::source_aborted());
                }
                Err(SymError::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    self.bump_error_budget("repeated decoder resets")?;
                    continue;
                }
                Err(SymError::DecodeError(_)) => {
                    self.bump_error_budget("exceeded consecutive demux error cap")?;
                    continue;
                }
                Err(err) => return Err(failures::decode_failed(format!("demux error: {err}"))),
            };
            if packet.track_id != self.track_id {
                skipped_other += 1;
                if skipped_other >= MAX_SKIPPED_OTHER_TRACK_PACKETS {
                    return Err(failures::decode_failed(
                        "too many consecutive non-audio packets",
                    ));
                }
                continue;
            }
            if packet.data.len() > MAX_PACKET_DATA_BYTES {
                return Err(failures::decode_failed("audio packet exceeds 4 MiB cap"));
            }
            return Ok(Some(packet));
        }
    }

    fn bump_error_budget(&mut self, msg: &'static str) -> Fallible<()> {
        self.consecutive_errors += 1;
        if self.consecutive_errors >= MAX_CONSECUTIVE_DECODE_ERRORS {
            return Err(failures::decode_failed(msg));
        }
        Ok(())
    }
}
