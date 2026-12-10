//! Ogg Opus streaming track decoder (`opus-pure`) with exact `pre_skip` and
//! EOS granule trimming plus Ogg page bisection seek with 80 ms preroll.

use std::collections::VecDeque;
use std::io::{Seek, SeekFrom};

use opus_pure::{MAX_PACKET_SAMPLES, OpusDecoder, OpusMSDecoder};
use symphonia::core::io::MediaSource;
use timbre_client_kernel::Fallible;

use crate::events::failures;
pub(crate) use crate::ogg_opus::ms_to_samples;
use crate::ogg_opus::{
    HEADER_TYPE_CONTINUED, HEADER_TYPE_EOS, ParsedOpusHead, map_io_err, opus_output_gain_linear,
    read_opus_headers, read_page_at_cursor, vorbis_to_smpte,
};
use crate::ogg_seek::{bisect_ogg_page, find_last_granule};
use crate::source::AbortableSource;

pub(crate) const OPUS_RATE_U32: u32 = 48_000;
const OPUS_RATE_I32: i32 = 48_000;
const PREROLL_SAMPLES_48K: u64 = 3_840; // 80 ms per RFC 7845 section 4.6
const MAX_DISCARD_SAMPLES_48K: u64 = 10 * 48_000;
const MAX_CONSECUTIVE_ERRORS: u32 = 64;
const MAX_SKIPPED_PAGES: u32 = 1024;
const MAX_PACKET_BYTES: usize = 16 * 1024 * 1024;

pub(crate) enum CoreDecoder {
    Standard { dec: Box<OpusDecoder>, gain: f32 },
    Multistream { dec: OpusMSDecoder, gain: f32 },
}

impl CoreDecoder {
    pub(crate) fn from_head(head: ParsedOpusHead) -> Fallible<Self> {
        let gain = opus_output_gain_linear(head.output_gain_q8);
        if head.mapping_family == 0 {
            let dec = OpusDecoder::new(OPUS_RATE_I32, usize::from(head.channels))
                .map_err(|e| failures::decode_failed(format!("opus decoder init: {e}")))?;
            Ok(Self::Standard {
                dec: Box::new(dec),
                gain,
            })
        } else {
            let dec = OpusMSDecoder::new(
                OPUS_RATE_I32,
                usize::from(head.channels),
                head.mapping_family,
            )
            .map_err(|e| failures::decode_failed(format!("opus ms decoder init: {e}")))?;
            Ok(Self::Multistream { dec, gain })
        }
    }

    pub(crate) fn decode(
        &mut self,
        packet: &[u8],
        channels: usize,
        out: &mut [f32],
    ) -> Result<usize, opus_pure::Error> {
        let (n, gain) = match self {
            Self::Standard { dec, gain } => (dec.decode(packet, MAX_PACKET_SAMPLES, out)?, *gain),
            Self::Multistream { dec, gain } => {
                (dec.decode(packet, MAX_PACKET_SAMPLES, out)?, *gain)
            }
        };
        if (gain - 1.0).abs() > f32::EPSILON
            && let Some(slice) = out.get_mut(..n * channels)
        {
            for sample in slice {
                *sample *= gain;
            }
        }
        Ok(n)
    }
}

struct QueuedPacket {
    data: Vec<u8>,
    page_granule: i64,
    on_eos_page: bool,
}

/// Streaming Ogg Opus track decoder supporting exact gapless trimming and seeking.
pub(crate) struct OpusTrackDecoder {
    source: AbortableSource,
    head: ParsedOpusHead,
    serial: u32,
    audio_start: u64,
    byte_len: Option<u64>,
    total_samples_48k: Option<u64>,
    eos_granule_cap: Option<u64>,
    decoder: CoreDecoder,
    target_granule: u64,
    cur_granule: u64,
    max_discard_remaining: u64,
    partial_packet: Vec<u8>,
    pending_packets: VecDeque<QueuedPacket>,
    saw_eos: bool,
    consecutive_errors: u32,
    block_buf: Vec<f32>,
    eof: bool,
}

impl OpusTrackDecoder {
    /// Open an Ogg Opus source at sample 0, ready to trim `pre_skip` and EOS padding.
    pub(crate) fn open(mut source: AbortableSource) -> Fallible<Self> {
        let (head, serial, audio_start) = read_opus_headers(&mut source)?;
        let byte_len = source.byte_len();
        let total_samples_48k = if source.is_seekable()
            && let Some(len) = byte_len
        {
            let total = find_last_granule(&mut source, serial, audio_start, len)?
                .map(|g| g.saturating_sub(u64::from(head.pre_skip)));
            source
                .seek(SeekFrom::Start(audio_start))
                .map_err(|e| map_io_err(&e))?;
            total
        } else {
            None
        };

        let decoder = CoreDecoder::from_head(head)?;
        let ch = usize::from(head.channels);
        let pre_skip = u64::from(head.pre_skip);
        let eos_granule_cap = total_samples_48k.map(|t| t.saturating_add(pre_skip));

        Ok(Self {
            source,
            head,
            serial,
            audio_start,
            byte_len,
            total_samples_48k,
            eos_granule_cap,
            decoder,
            target_granule: pre_skip,
            cur_granule: 0,
            max_discard_remaining: MAX_DISCARD_SAMPLES_48K.saturating_add(pre_skip),
            partial_packet: Vec::new(),
            pending_packets: VecDeque::new(),
            saw_eos: false,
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

    pub(crate) fn is_seekable(&self) -> bool {
        self.source.is_seekable()
    }

    /// Seek to `target_ms`, returning the exact `actual_start_sample` at 48 kHz.
    pub(crate) fn seek_ms(&mut self, target_ms: u64) -> Fallible<u64> {
        let pre_skip = u64::from(self.head.pre_skip);
        let target_sample = ms_to_samples(target_ms, OPUS_RATE_U32);
        if let Some(total) = self.total_samples_48k
            && target_sample >= total
        {
            self.eof = true;
            self.saw_eos = true;
            self.pending_packets.clear();
            self.partial_packet.clear();
            return Ok(total);
        }

        if !self.source.is_seekable() {
            return Err(failures::seek_failed(
                "cannot seek inside non-seekable Ogg Opus stream",
            ));
        }

        let target_granule = pre_skip
            .checked_add(target_sample)
            .ok_or_else(|| failures::seek_failed("opus target granule overflow"))?;
        let (seek_offset, start_granule) = if target_sample == 0 {
            (self.audio_start, 0u64)
        } else {
            let seek_granule = target_granule.saturating_sub(PREROLL_SAMPLES_48K);
            if seek_granule <= pre_skip {
                (self.audio_start, 0u64)
            } else {
                let len = self
                    .byte_len
                    .or_else(|| self.source.byte_len())
                    .ok_or_else(|| failures::seek_failed("missing byte length for opus seek"))?;
                bisect_ogg_page(
                    &mut self.source,
                    self.serial,
                    self.audio_start,
                    len,
                    seek_granule,
                )?
            }
        };

        let max_discard = MAX_DISCARD_SAMPLES_48K.saturating_add(pre_skip);
        let effective_target = target_granule.min(start_granule.saturating_add(max_discard));
        let actual_start_sample = effective_target.saturating_sub(pre_skip);

        self.source
            .seek(SeekFrom::Start(seek_offset))
            .map_err(|e| map_io_err(&e))?;
        self.decoder = CoreDecoder::from_head(self.head)?;
        self.cur_granule = start_granule;
        self.target_granule = effective_target;
        self.max_discard_remaining = max_discard;
        self.partial_packet.clear();
        self.pending_packets.clear();
        self.saw_eos = false;
        self.eof = false;
        self.consecutive_errors = 0;

        Ok(actual_start_sample)
    }

    /// Decode the next interleaved 48 kHz PCM block into `out`.
    pub(crate) fn read_next_pcm(&mut self, out: &mut Vec<f32>) -> Fallible<bool> {
        out.clear();
        if self.eof {
            return Ok(false);
        }
        let ch = usize::from(self.head.channels);
        while out.is_empty() {
            let Some(pkt) = self.next_packet()? else {
                self.eof = true;
                return Ok(false);
            };
            let decoded_frames =
                if let Ok(n) = self.decoder.decode(&pkt.data, ch, &mut self.block_buf) {
                    self.consecutive_errors = 0;
                    n
                } else {
                    self.consecutive_errors += 1;
                    if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                        return Err(failures::decode_failed("opus exceeded decode error limit"));
                    }
                    continue;
                };

            let frames_u64 = u64::try_from(decoded_frames).unwrap_or(0);
            let pkt_start = self.cur_granule;
            let mut pkt_end = pkt_start.saturating_add(frames_u64);
            self.cur_granule = pkt_end;

            if pkt.on_eos_page && pkt.page_granule >= 0 {
                let eos_g = u64::try_from(pkt.page_granule).unwrap_or(pkt_end);
                pkt_end = pkt_end.min(eos_g);
            }
            if let Some(cap) = self.eos_granule_cap {
                pkt_end = pkt_end.min(cap);
            }

            if pkt_end <= self.target_granule {
                if self.max_discard_remaining < frames_u64 {
                    self.target_granule = self.cur_granule;
                } else {
                    self.max_discard_remaining -= frames_u64;
                }
                continue;
            }

            let skip_frames = usize::try_from(self.target_granule.saturating_sub(pkt_start))
                .unwrap_or(0)
                .min(decoded_frames);
            let keep_end = usize::try_from(pkt_end.saturating_sub(pkt_start))
                .unwrap_or(decoded_frames)
                .min(decoded_frames);
            if keep_end > skip_frames
                && let Some(slice) = self.block_buf.get(skip_frames * ch..keep_end * ch)
            {
                if self.head.mapping_family == 1 && ch > 2 {
                    vorbis_to_smpte(slice, ch, out);
                } else {
                    out.extend_from_slice(slice);
                }
            }
        }
        Ok(true)
    }

    fn next_packet(&mut self) -> Fallible<Option<QueuedPacket>> {
        let mut skipped_pages = 0u32;
        loop {
            if let Some(pkt) = self.pending_packets.pop_front() {
                return Ok(Some(pkt));
            }
            if self.saw_eos {
                return Ok(None);
            }
            let Some(page) = read_page_at_cursor(&mut self.source)? else {
                self.saw_eos = true;
                return Ok(None);
            };
            if page.serial != self.serial {
                skipped_pages += 1;
                if skipped_pages >= MAX_SKIPPED_PAGES {
                    return Err(failures::decode_failed(
                        "too many consecutive non-audio Ogg pages",
                    ));
                }
                continue;
            }
            let is_cont = (page.header_type & HEADER_TYPE_CONTINUED) != 0;
            let is_eos = (page.header_type & HEADER_TYPE_EOS) != 0;
            if is_cont && self.partial_packet.is_empty() {
                let mut offset = 0usize;
                let mut seg_idx = 0usize;
                while let Some(&lace) = page.segments.get(seg_idx) {
                    offset += usize::from(lace);
                    seg_idx += 1;
                    if lace < 255 {
                        break;
                    }
                }
                self.queue_segments(
                    page.segments.get(seg_idx..).unwrap_or(&[]),
                    page.payload.get(offset..).unwrap_or(&[]),
                    page.granule,
                    is_eos,
                )?;
            } else {
                if !is_cont {
                    self.partial_packet.clear();
                }
                self.queue_segments(&page.segments, &page.payload, page.granule, is_eos)?;
            }
            if is_eos {
                self.saw_eos = true;
                if let Ok(eos_g) = u64::try_from(page.granule) {
                    self.eos_granule_cap =
                        Some(self.eos_granule_cap.map_or(eos_g, |prev| prev.min(eos_g)));
                }
            }
            if self.pending_packets.is_empty() && !self.saw_eos {
                skipped_pages += 1;
                if skipped_pages >= MAX_SKIPPED_PAGES {
                    return Err(failures::decode_failed(
                        "too many consecutive empty Ogg pages",
                    ));
                }
            }
        }
    }

    fn queue_segments(
        &mut self,
        segments: &[u8],
        payload: &[u8],
        granule: i64,
        is_eos: bool,
    ) -> Fallible<()> {
        let mut off = 0usize;
        for &lace in segments {
            let len = usize::from(lace);
            let Some(chunk) = payload.get(off..off + len) else {
                return Err(failures::decode_failed("ogg page payload truncated"));
            };
            off += len;
            if self.partial_packet.len().saturating_add(len) > MAX_PACKET_BYTES {
                return Err(failures::decode_failed(
                    "ogg opus packet exceeds 16 MiB cap",
                ));
            }
            self.partial_packet.extend_from_slice(chunk);
            if lace < 255 {
                let data = std::mem::take(&mut self.partial_packet);
                if !data.is_empty() {
                    self.pending_packets.push_back(QueuedPacket {
                        data,
                        page_granule: granule,
                        on_eos_page: is_eos,
                    });
                }
            }
        }
        Ok(())
    }
}
