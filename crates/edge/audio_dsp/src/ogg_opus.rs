//! Ogg page reading, RFC 3533 CRC-32 verification, `OpusHead` parsing, and
//! Vorbis-to-SMPTE channel permutation.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use symphonia::core::io::MediaSource;
use timbre_client_kernel::{ClientFailure, Fallible};

use crate::channels::validate_audio_params;
use crate::events::failures;
use crate::source::{AbortableSource, is_source_aborted};

pub(crate) const CAPTURE_PATTERN: [u8; 4] = *b"OggS";
pub(crate) const PAGE_HEADER_LEN: usize = 27;
pub(crate) const MAX_SEGMENTS: usize = 255;
pub(crate) const HEADER_TYPE_CONTINUED: u8 = 0x01;
pub(crate) const HEADER_TYPE_BOS: u8 = 0x02;
pub(crate) const HEADER_TYPE_EOS: u8 = 0x04;

const MAX_OPUS_TAGS_PAGES: usize = 64;
const MAX_OPUS_TAGS_BYTES: usize = 1024 * 1024;
const OGG_CRC_POLY: u32 = 0x04c1_1db7;
const OGG_CRC_TABLE: [u32; 256] = build_crc_table();

const VORBIS_LAYOUTS: [(u8, u8, &[u8]); 8] = [
    (1, 0, &[0]),
    (1, 1, &[0, 1]),
    (2, 1, &[0, 2, 1]),
    (2, 2, &[0, 1, 2, 3]),
    (3, 2, &[0, 4, 1, 2, 3]),
    (4, 2, &[0, 4, 1, 2, 3, 5]),
    (4, 3, &[0, 4, 1, 2, 3, 5, 6]),
    (5, 3, &[0, 6, 1, 2, 3, 4, 5, 7]),
];

const fn build_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0u32;
    let mut tail = table.as_mut_slice();
    while let [entry, rest @ ..] = tail {
        let mut r = index << 24;
        let mut bit = 0;
        while bit < 8 {
            r = if r & 0x8000_0000 != 0 {
                (r << 1) ^ OGG_CRC_POLY
            } else {
                r << 1
            };
            bit += 1;
        }
        *entry = r;
        index += 1;
        tail = rest;
    }
    table
}

fn ogg_crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        let idx = usize::from(u8::try_from(crc >> 24).unwrap_or(0) ^ byte);
        let entry = OGG_CRC_TABLE.get(idx).copied().unwrap_or(0);
        crc = (crc << 8) ^ entry;
    }
    crc
}

pub(crate) fn ogg_crc32_page(header_27: &[u8], segments: &[u8], payload: &[u8]) -> u32 {
    let mut crc = ogg_crc32_update(0, header_27.get(..22).unwrap_or(&[]));
    crc = ogg_crc32_update(crc, &[0u8; 4]);
    crc = ogg_crc32_update(crc, header_27.get(26..27).unwrap_or(&[]));
    crc = ogg_crc32_update(crc, segments);
    ogg_crc32_update(crc, payload)
}

pub(crate) fn map_io_err(err: &std::io::Error) -> Box<ClientFailure> {
    if is_source_aborted(err) || err.kind() == ErrorKind::Interrupted {
        failures::source_aborted()
    } else {
        failures::source_io(err.to_string())
    }
}

/// One CRC-verified Ogg page read sequentially from a source.
pub(crate) struct ParsedPage {
    pub(crate) header_type: u8,
    pub(crate) granule: i64,
    pub(crate) serial: u32,
    pub(crate) segments: Vec<u8>,
    pub(crate) payload: Vec<u8>,
}

/// Validated `OpusHead` metadata fields.
#[derive(Clone, Copy)]
pub(crate) struct ParsedOpusHead {
    pub(crate) channels: u8,
    pub(crate) pre_skip: u16,
    pub(crate) output_gain_q8: i16,
    pub(crate) mapping_family: u8,
}

/// Sniff whether `source` begins with an Ogg page carrying `OpusHead` without
/// requiring seekability on live streaming sources.
pub(crate) fn is_ogg_opus(source: &mut AbortableSource) -> Fallible<bool> {
    let buf = source.peek_header().map_err(|e| map_io_err(&e))?;
    if buf.len() < PAGE_HEADER_LEN + 9 || buf.get(..4) != Some(CAPTURE_PATTERN.as_slice()) {
        return Ok(false);
    }
    let seg_count = usize::from(buf.get(26).copied().unwrap_or(0));
    let pkt_start = PAGE_HEADER_LEN.saturating_add(seg_count);
    Ok(buf.get(pkt_start..pkt_start + 8) == Some(b"OpusHead".as_slice()))
}

/// Read and CRC-verify the next Ogg page from `source`'s current cursor.
pub(crate) fn read_page_at_cursor(source: &mut AbortableSource) -> Fallible<Option<ParsedPage>> {
    let mut raw_hdr = [0u8; PAGE_HEADER_LEN];
    let n = read_up_to(source, &mut raw_hdr)?;
    if n == 0 {
        return Ok(None);
    }
    if n < PAGE_HEADER_LEN {
        return Err(failures::decode_failed("truncated ogg page header"));
    }
    if raw_hdr.get(..4) != Some(CAPTURE_PATTERN.as_slice()) || raw_hdr.get(4) != Some(&0) {
        return Err(failures::decode_failed(
            "bad ogg page capture pattern or version",
        ));
    }
    let header_type = raw_hdr.get(5).copied().unwrap_or(0);
    let granule = i64::from_le_bytes(read_array_8(&raw_hdr, 6));
    let serial = u32::from_le_bytes(read_array_4(&raw_hdr, 14));
    let expected_crc = u32::from_le_bytes(read_array_4(&raw_hdr, 22));
    let is_eos = (header_type & HEADER_TYPE_EOS) != 0;
    let seg_count = usize::from(raw_hdr.get(26).copied().unwrap_or(0));
    if (seg_count == 0 && !is_eos) || seg_count > MAX_SEGMENTS {
        return Err(failures::decode_failed("invalid ogg segment count"));
    }
    let mut segments = vec![0u8; seg_count];
    if read_up_to(source, &mut segments)? < seg_count {
        return Err(failures::decode_failed("truncated ogg segment table"));
    }
    let payload_len: usize = segments.iter().map(|&s| usize::from(s)).sum();
    let mut payload = vec![0u8; payload_len];
    if read_up_to(source, &mut payload)? < payload_len {
        return Err(failures::decode_failed("truncated ogg page payload"));
    }
    if ogg_crc32_page(&raw_hdr, &segments, &payload) != expected_crc {
        return Err(failures::decode_failed("ogg page CRC mismatch"));
    }
    Ok(Some(ParsedPage {
        header_type,
        granule,
        serial,
        segments,
        payload,
    }))
}

/// Parse `OpusHead` and skip bounded `OpusTags` pages, leaving `source` at `audio_start`.
pub(crate) fn read_opus_headers(
    source: &mut AbortableSource,
) -> Fallible<(ParsedOpusHead, u32, u64)> {
    if source.is_seekable() {
        source
            .seek(SeekFrom::Start(0))
            .map_err(|e| map_io_err(&e))?;
    }
    let p0 = read_page_at_cursor(source)?
        .ok_or_else(|| failures::decode_failed("empty ogg opus stream"))?;
    if (p0.header_type & HEADER_TYPE_BOS) == 0 {
        return Err(failures::decode_failed("ogg opus page 0 missing BOS flag"));
    }
    if p0.segments.last().copied().unwrap_or(255) == 255 || p0.payload.len() > 1024 {
        return Err(failures::decode_failed("invalid ogg opus head page"));
    }
    let head = parse_opus_head(&p0.payload)?;
    let serial = p0.serial;

    let mut total_tags_bytes = 0usize;
    let mut saw_magic = false;
    for _ in 0..MAX_OPUS_TAGS_PAGES {
        let page = read_page_at_cursor(source)?
            .ok_or_else(|| failures::decode_failed("truncated ogg opus tags header"))?;
        if page.serial != serial {
            return Err(failures::decode_failed("ogg opus tags serial mismatch"));
        }
        if !saw_magic {
            if page.payload.get(..8) != Some(b"OpusTags".as_slice()) {
                return Err(failures::decode_failed("missing OpusTags header packet"));
            }
            saw_magic = true;
        }
        total_tags_bytes = total_tags_bytes.saturating_add(page.payload.len());
        if total_tags_bytes > MAX_OPUS_TAGS_BYTES {
            return Err(failures::decode_failed("OpusTags header exceeds 1 MiB cap"));
        }
        if page.segments.last().is_some_and(|&s| s < 255) {
            let audio_start = source.stream_position().map_err(|e| map_io_err(&e))?;
            return Ok((head, serial, audio_start));
        }
    }
    Err(failures::decode_failed("OpusTags spans too many Ogg pages"))
}

pub(crate) fn parse_opus_head(pkt: &[u8]) -> Fallible<ParsedOpusHead> {
    if pkt.len() < 19 || pkt.get(..8) != Some(b"OpusHead".as_slice()) {
        return Err(failures::decode_failed("missing OpusHead magic"));
    }
    let version = pkt.get(8).copied().unwrap_or(0);
    if (version & 0xF0) != 0 {
        return Err(failures::unsupported("unsupported OpusHead version"));
    }
    let channels = pkt.get(9).copied().unwrap_or(0);
    validate_audio_params(48_000, channels)?;
    let pre_skip = u16::from_le_bytes(
        pkt.get(10..12)
            .and_then(|s| s.first_chunk::<2>())
            .copied()
            .unwrap_or([0; 2]),
    );
    let output_gain_q8 = i16::from_le_bytes(
        pkt.get(16..18)
            .and_then(|s| s.first_chunk::<2>())
            .copied()
            .unwrap_or([0; 2]),
    );
    let mapping_family = pkt.get(18).copied().unwrap_or(255);
    match mapping_family {
        0 => {
            if channels > 2 || pkt.len() != 19 {
                return Err(failures::decode_failed("invalid family-0 OpusHead layout"));
            }
        }
        1 => {
            let need = 21 + usize::from(channels);
            if pkt.len() != need {
                return Err(failures::decode_failed("invalid family-1 OpusHead length"));
            }
            let stream_count = pkt.get(19).copied().unwrap_or(0);
            let coupled_count = pkt.get(20).copied().unwrap_or(0);
            let mapping = pkt.get(21..need).unwrap_or(&[]);
            let expected = VORBIS_LAYOUTS
                .get(usize::from(channels.saturating_sub(1)))
                .ok_or_else(|| failures::unsupported("unsupported surround channel count"))?;
            if (stream_count, coupled_count, mapping) != *expected {
                return Err(failures::unsupported(
                    "unsupported custom Opus channel mapping",
                ));
            }
        }
        _ => {
            return Err(failures::unsupported(format!(
                "unsupported opus channel mapping family {mapping_family}"
            )));
        }
    }
    Ok(ParsedOpusHead {
        channels,
        pre_skip,
        output_gain_q8,
        mapping_family,
    })
}

/// Convert Vorbis/Ogg Opus family-1 channel order into SMPTE order for BS.775 downmix.
pub(crate) fn vorbis_to_smpte(input: &[f32], ch: usize, out: &mut Vec<f32>) {
    out.reserve(input.len());
    for frame in input.chunks_exact(ch) {
        let g = |i: usize| frame.get(i).copied().unwrap_or(0.0);
        match ch {
            3 => out.extend_from_slice(&[g(0), g(2), g(1)]),
            5 => out.extend_from_slice(&[g(0), g(2), g(1), g(3), g(4)]),
            6 => out.extend_from_slice(&[g(0), g(2), g(1), g(5), g(3), g(4)]),
            7 => out.extend_from_slice(&[g(0), g(2), g(1), g(6), g(5), g(3), g(4)]),
            8 => out.extend_from_slice(&[g(0), g(2), g(1), g(7), g(5), g(6), g(3), g(4)]),
            _ => out.extend_from_slice(frame),
        }
    }
}

pub(crate) fn read_array_4(slice: &[u8], off: usize) -> [u8; 4] {
    slice
        .get(off..off + 4)
        .and_then(|s| s.first_chunk::<4>())
        .copied()
        .unwrap_or([0u8; 4])
}

pub(crate) fn read_array_8(slice: &[u8], off: usize) -> [u8; 8] {
    slice
        .get(off..off + 8)
        .and_then(|s| s.first_chunk::<8>())
        .copied()
        .unwrap_or([0u8; 8])
}

pub(crate) fn ms_to_samples(ms: u64, sample_rate: u32) -> u64 {
    let samples = (u128::from(ms) * u128::from(sample_rate.max(1))) / 1_000;
    u64::try_from(samples).unwrap_or(u64::MAX)
}

pub(crate) fn opus_output_gain_linear(output_gain_q8: i16) -> f32 {
    if output_gain_q8 == 0 {
        1.0
    } else {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "OpusHead output gain factor is applied to f32 decoded PCM"
        )]
        {
            10.0f64.powf(f64::from(output_gain_q8) / (256.0 * 20.0)) as f32
        }
    }
}

pub(crate) fn read_up_to(source: &mut AbortableSource, buf: &mut [u8]) -> Fallible<usize> {
    let mut total = 0usize;
    while total < buf.len() {
        let Some(dst) = buf.get_mut(total..) else {
            break;
        };
        let n = source.read(dst).map_err(|e| map_io_err(&e))?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}
