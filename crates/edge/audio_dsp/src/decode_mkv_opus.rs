//! Container-agnostic Opus decoder for Symphonia-demuxed Matroska/WebM streams.
//!
//! Symphonia 0.6 demuxes Matroska/WebM `A_OPUS` tracks and surfaces the raw
//! RFC 7845 `OpusHead` bytes in `params.extra_data`, but ships no built-in
//! Opus decoder. This adapter drives `opus-pure` directly off the demuxed
//! packets, applies `OpusHead.pre_skip` once, honors `output_gain_q8`, remaps
//! family-1 surround channels to SMPTE order, and seeks with 80 ms preroll.

use std::io::ErrorKind;

use opus_pure::MAX_PACKET_SAMPLES;
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::errors::{Error as SymError, SeekErrorKind};
use symphonia::core::formats::{FormatReader, MediaInfo, SeekMode, SeekTo, Track};
use symphonia::core::units::{Time, TimeBase, Timestamp};
use timbre_client_kernel::Fallible;

use crate::decode_opus::OPUS_RATE_U32;
use crate::events::failures;
use crate::ogg_opus::{ParsedOpusHead, ms_to_samples, parse_opus_head, vorbis_to_smpte};
use crate::opus_core::CoreDecoder;
use crate::source::is_source_aborted;
use crate::symphonia_seek::{dur_to_samples, ts_to_samples_and_priming};

const OPUS_PREROLL_MS: u64 = 80;
const MAX_DISCARD_SAMPLES_48K: u64 = 10 * 48_000;
const MAX_CONSECUTIVE_ERRORS: u32 = 64;
const MAX_SKIPPED_OTHER_PACKETS: u32 = 1024;
const MAX_PACKETS_PER_READ: u32 = 16_384;
const MAX_PACKET_BYTES: usize = 4 * 1024 * 1024;

/// Streaming Matroska/WebM Opus decoder backed by Symphonia demux + `opus-pure`.
pub(crate) struct MkvOpusTrackDecoder {
    format: Box<dyn FormatReader>,
    track_id: u32,
    head: ParsedOpusHead,
    decoder: CoreDecoder,
    seekable: bool,
    total_samples_48k: Option<u64>,
    time_base: Option<TimeBase>,
    start_ts: Timestamp,
    pre_skip_remaining: u64,
    discard_remaining: u64,
    consecutive_errors: u32,
    block_buf: Vec<f32>,
    eof: bool,
}

impl MkvOpusTrackDecoder {
    /// Construct a Matroska/WebM Opus decoder from an already-probed Symphonia
    /// [`FormatReader`] whose default audio track has `CODEC_ID_OPUS`.
    pub(crate) fn from_probed(
        format: Box<dyn FormatReader>,
        track: &Track,
        params: &AudioCodecParameters,
        seekable: bool,
    ) -> Fallible<Self> {
        let extra = params
            .extra_data
            .as_deref()
            .ok_or_else(|| failures::decode_failed("opus container track missing OpusHead"))?;
        let head = parse_opus_head(extra)?;
        let decoder = CoreDecoder::from_head(head)?;
        let total_samples_48k = track
            .num_frames
            .or_else(|| media_info_duration_samples(format.media_info(), OPUS_RATE_U32))
            .map(|raw| raw.saturating_sub(u64::from(head.pre_skip)));
        let ch = usize::from(head.channels);
        Ok(Self {
            format,
            track_id: track.id,
            head,
            decoder,
            seekable,
            total_samples_48k,
            time_base: track.time_base,
            start_ts: track.start_ts,
            // Apply OpusHead.pre_skip once (do not double-apply MKV CodecDelay).
            pre_skip_remaining: u64::from(head.pre_skip),
            discard_remaining: 0,
            consecutive_errors: 0,
            block_buf: vec![0.0f32; MAX_PACKET_SAMPLES * ch],
            eof: false,
        })
    }

    pub(crate) const fn sample_rate() -> u32 {
        OPUS_RATE_U32
    }

    pub(crate) const fn channels(&self) -> u8 {
        self.head.channels
    }

    pub(crate) const fn total_samples(&self) -> Option<u64> {
        self.total_samples_48k
    }

    pub(crate) const fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// Seek to `target_ms` with RFC 7845 80 ms decoder preroll, returning the
    /// exact landed `actual_start_sample` at 48 kHz.
    pub(crate) fn seek_ms(&mut self, target_ms: u64) -> Fallible<u64> {
        if !self.seekable {
            return Err(failures::seek_failed(
                "cannot seek inside non-seekable MKV Opus stream",
            ));
        }
        let target_sample = ms_to_samples(target_ms, OPUS_RATE_U32);
        if let Some(total) = self.total_samples_48k
            && target_sample >= total
        {
            self.eof = true;
            return Ok(total);
        }

        let request_ms = target_ms.saturating_sub(OPUS_PREROLL_MS);
        let secs = i64::try_from(request_ms / 1_000)
            .map_err(|_| failures::seek_failed("mkv opus seek offset exceeds Time range"))?;
        let nanos = u32::try_from((request_ms % 1_000) * 1_000_000).unwrap_or(0);
        let seek_time =
            Time::try_new(secs, nanos).ok_or_else(|| failures::seek_failed("invalid seek time"))?;

        let result = match self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: seek_time,
                track_id: Some(self.track_id),
            },
        ) {
            Err(SymError::Unsupported(_)) => self.format.seek(
                SeekMode::Coarse,
                SeekTo::Time {
                    time: seek_time,
                    track_id: Some(self.track_id),
                },
            ),
            other => other,
        };

        match result {
            Ok(sought) => {
                self.decoder = CoreDecoder::from_head(self.head)?;
                let (landed, _) = ts_to_samples_and_priming(
                    sought.actual_ts,
                    self.start_ts,
                    self.time_base,
                    OPUS_RATE_U32,
                    false,
                );
                // Re-apply pre_skip only when landing back at the very start of the track.
                self.pre_skip_remaining = if landed == 0 {
                    u64::from(self.head.pre_skip)
                } else {
                    0
                };
                self.discard_remaining = target_sample
                    .saturating_sub(landed)
                    .min(MAX_DISCARD_SAMPLES_48K);
                self.consecutive_errors = 0;
                self.eof = false;
                Ok(landed.saturating_add(self.discard_remaining))
            }
            Err(SymError::SeekError(SeekErrorKind::OutOfRange)) => {
                self.eof = true;
                Ok(self.total_samples_48k.unwrap_or(target_sample))
            }
            Err(SymError::IoError(err))
                if is_source_aborted(&err) || err.kind() == ErrorKind::Interrupted =>
            {
                Err(failures::source_aborted())
            }
            Err(err) => Err(failures::seek_failed(format!(
                "mkv opus seek failed: {err}"
            ))),
        }
    }

    /// Decode the next interleaved 48 kHz PCM block into `out`.
    pub(crate) fn read_next_pcm(&mut self, out: &mut Vec<f32>) -> Fallible<bool> {
        out.clear();
        if self.eof {
            return Ok(false);
        }
        let ch = usize::from(self.head.channels);
        let mut packets_seen = 0u32;

        while out.is_empty() {
            packets_seen += 1;
            if packets_seen > MAX_PACKETS_PER_READ {
                return Err(failures::decode_failed(
                    "mkv opus exceeded packet budget while reading",
                ));
            }
            let Some(packet) = self.next_track_packet()? else {
                self.eof = true;
                return Ok(false);
            };
            let decoded_frames =
                if let Ok(n) = self.decoder.decode(&packet.data, ch, &mut self.block_buf) {
                    self.consecutive_errors = 0;
                    n
                } else {
                    self.bump_error_budget("mkv opus exceeded decode error cap")?;
                    continue;
                };
            if decoded_frames == 0 {
                continue;
            }

            let mut start_frame = 0usize;
            if self.pre_skip_remaining > 0 {
                let drop_n = usize::try_from(self.pre_skip_remaining)
                    .unwrap_or(decoded_frames)
                    .min(decoded_frames);
                self.pre_skip_remaining -= u64::try_from(drop_n).unwrap_or(0);
                start_frame += drop_n;
            }
            if self.discard_remaining > 0 && start_frame < decoded_frames {
                let avail = decoded_frames - start_frame;
                let drop_n = usize::try_from(self.discard_remaining)
                    .unwrap_or(avail)
                    .min(avail);
                self.discard_remaining -= u64::try_from(drop_n).unwrap_or(0);
                start_frame += drop_n;
            }

            let trim_end = dur_to_samples(packet.trim_end, self.time_base, OPUS_RATE_U32);
            let end_frame = decoded_frames
                .saturating_sub(usize::try_from(trim_end).unwrap_or(0))
                .max(start_frame);
            if end_frame <= start_frame {
                continue;
            }

            if let Some(slice) = self.block_buf.get(start_frame * ch..end_frame * ch) {
                if self.head.mapping_family == 1 && ch > 2 {
                    vorbis_to_smpte(slice, ch, out);
                } else {
                    out.extend_from_slice(slice);
                }
            }
        }
        Ok(true)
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
                    self.decoder = CoreDecoder::from_head(self.head)?;
                    self.bump_error_budget("mkv opus repeated decoder resets")?;
                    continue;
                }
                Err(SymError::DecodeError(_)) => {
                    self.bump_error_budget("mkv opus exceeded demux error cap")?;
                    continue;
                }
                Err(err) => return Err(failures::decode_failed(format!("mkv demux error: {err}"))),
            };
            if packet.track_id != self.track_id {
                skipped_other += 1;
                if skipped_other >= MAX_SKIPPED_OTHER_PACKETS {
                    return Err(failures::decode_failed(
                        "too many consecutive non-audio mkv packets",
                    ));
                }
                continue;
            }
            if packet.data.len() > MAX_PACKET_BYTES {
                return Err(failures::decode_failed("mkv opus packet exceeds 4 MiB cap"));
            }
            return Ok(Some(packet));
        }
    }

    fn bump_error_budget(&mut self, msg: &'static str) -> Fallible<()> {
        self.consecutive_errors += 1;
        if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
            return Err(failures::decode_failed(msg));
        }
        Ok(())
    }
}

fn media_info_duration_samples(info: &MediaInfo, sample_rate: u32) -> Option<u64> {
    let dur = info.duration?;
    let tb = info.time_base?;
    let num = u128::from(dur.get()) * u128::from(tb.numer.get()) * u128::from(sample_rate);
    let den = u128::from(tb.denom.get());
    u64::try_from(num / den).ok()
}
