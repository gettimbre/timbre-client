//! Reverse tail granule scanning and Ogg page bisection seek for Ogg Opus streams.

use std::io::{Seek, SeekFrom};

use timbre_client_kernel::Fallible;

use crate::ogg_opus::{
    CAPTURE_PATTERN, HEADER_TYPE_EOS, MAX_SEGMENTS, PAGE_HEADER_LEN, map_io_err, ogg_crc32_page,
    read_array_4, read_array_8, read_up_to,
};
use crate::source::AbortableSource;

const REVERSE_SCAN_BYTES: u64 = 65_536;
const PAGE_SEARCH_WINDOW: usize = 131_072;
/// Maximum RFC 3533 Ogg page size (`27 + 255 + 255 * 255` bytes).
const MAX_OGG_PAGE_BYTES: usize = 65_307;
const MAX_CRC_ATTEMPTS_PER_WINDOW: u32 = 64;

/// Reverse-scan up to 64 KiB from EOF for the final valid granule position of `serial`.
pub(crate) fn find_last_granule(
    source: &mut AbortableSource,
    serial: u32,
    audio_start: u64,
    byte_len: u64,
) -> Fallible<Option<u64>> {
    if byte_len <= audio_start {
        return Ok(None);
    }
    let start = byte_len.saturating_sub(REVERSE_SCAN_BYTES).max(audio_start);
    let len = usize::try_from(byte_len - start).unwrap_or(0);
    source
        .seek(SeekFrom::Start(start))
        .map_err(|e| map_io_err(&e))?;
    let mut buf = vec![0u8; len];
    let n = read_up_to(source, &mut buf)?;
    let slice = buf.get(..n).unwrap_or(&[]);

    let mut pos = slice.len().saturating_sub(PAGE_HEADER_LEN);
    let mut crc_attempts = 0u32;
    loop {
        if crc_attempts >= MAX_CRC_ATTEMPTS_PER_WINDOW {
            break;
        }
        if let Some((granule, _, _)) =
            parse_verified_page_in_slice(slice, pos, serial, &mut crc_attempts)
        {
            return Ok(u64::try_from(granule).ok());
        }
        if pos == 0 {
            break;
        }
        pos -= 1;
    }
    Ok(None)
}

/// Bisect `[audio_start, byte_len]` to find a non-continued page boundary whose
/// preceding page ended with `granule <= seek_granule`.
pub(crate) fn bisect_ogg_page(
    source: &mut AbortableSource,
    serial: u32,
    audio_start: u64,
    byte_len: u64,
    seek_granule: u64,
) -> Fallible<(u64, u64)> {
    let mut lo = audio_start;
    let mut hi = byte_len;
    let mut best_offset = audio_start;
    let mut best_granule = 0u64;

    for _ in 0..40 {
        if hi.saturating_sub(lo) < 4096 {
            break;
        }
        let mid = lo + (hi - lo) / 2;
        let Some((page_off, page_end, granule, ends_packet)) =
            find_page_from(source, serial, mid, hi, byte_len)?
        else {
            hi = mid;
            continue;
        };
        if granule <= seek_granule {
            if ends_packet {
                best_offset = page_end;
                best_granule = granule;
            }
            lo = page_end;
        } else {
            hi = page_off;
        }
    }
    Ok((best_offset, best_granule))
}

fn find_page_from(
    source: &mut AbortableSource,
    serial: u32,
    start: u64,
    limit: u64,
    source_len: u64,
) -> Fallible<Option<(u64, u64, u64, bool)>> {
    if start >= limit || start >= source_len {
        return Ok(None);
    }
    let start_window = usize::try_from(limit - start)
        .unwrap_or(PAGE_SEARCH_WINDOW)
        .min(PAGE_SEARCH_WINDOW);
    // Read past `limit` by up to one full Ogg page so any page starting in
    // `[start, limit)` is read and CRC-verified completely instead of truncated.
    let read_len = usize::try_from(source_len - start)
        .unwrap_or(usize::MAX)
        .min(start_window.saturating_add(MAX_OGG_PAGE_BYTES));
    source
        .seek(SeekFrom::Start(start))
        .map_err(|e| map_io_err(&e))?;
    let mut buf = vec![0u8; read_len];
    let n = read_up_to(source, &mut buf)?;
    let slice = buf.get(..n).unwrap_or(&[]);

    let mut pos = 0usize;
    let mut crc_attempts = 0u32;
    while pos < start_window
        && pos + PAGE_HEADER_LEN <= slice.len()
        && crc_attempts < MAX_CRC_ATTEMPTS_PER_WINDOW
    {
        if let Some((granule, total_len, ends_packet)) =
            parse_verified_page_in_slice(slice, pos, serial, &mut crc_attempts)
        {
            let page_off = start.saturating_add(u64::try_from(pos).unwrap_or(0));
            let page_end = page_off.saturating_add(total_len);
            if let Ok(g) = u64::try_from(granule) {
                return Ok(Some((page_off, page_end, g, ends_packet)));
            }
        }
        pos += 1;
    }
    Ok(None)
}

fn parse_verified_page_in_slice(
    slice: &[u8],
    pos: usize,
    target_serial: u32,
    crc_attempts: &mut u32,
) -> Option<(i64, u64, bool)> {
    let hdr = slice.get(pos..pos + PAGE_HEADER_LEN)?;
    if hdr.get(..4) != Some(CAPTURE_PATTERN.as_slice()) || hdr.get(4) != Some(&0) {
        return None;
    }
    let serial = u32::from_le_bytes(read_array_4(hdr, 14));
    if serial != target_serial {
        return None;
    }
    let granule = i64::from_le_bytes(read_array_8(hdr, 6));
    if granule < 0 {
        return None;
    }
    let is_eos = (*hdr.get(5)? & HEADER_TYPE_EOS) != 0;
    let seg_count = usize::from(*hdr.get(26)?);
    if (seg_count == 0 && !is_eos) || seg_count > MAX_SEGMENTS {
        return None;
    }
    let segs_start = pos + PAGE_HEADER_LEN;
    let segs = slice.get(segs_start..segs_start + seg_count)?;
    let payload_len: usize = segs.iter().map(|&s| usize::from(s)).sum();
    let payload_start = segs_start + seg_count;
    let payload = slice.get(payload_start..payload_start + payload_len)?;
    let total = PAGE_HEADER_LEN + seg_count + payload_len;
    if *crc_attempts >= MAX_CRC_ATTEMPTS_PER_WINDOW {
        return None;
    }
    *crc_attempts += 1;
    let expected_crc = u32::from_le_bytes(read_array_4(hdr, 22));
    if ogg_crc32_page(hdr, segs, payload) != expected_crc {
        return None;
    }
    let ends_packet = segs.last().is_none_or(|&s| s < 255);
    Some((granule, u64::try_from(total).ok()?, ends_packet))
}
