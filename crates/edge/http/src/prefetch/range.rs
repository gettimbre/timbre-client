//! RFC 9110 `Content-Range` parsing and range outcome types.

use crate::events::failures;
use bytes::Bytes;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

/// Result of fetching one range request (`206`, `200` reset, or `416`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RangeOutcome {
    /// `206 Partial Content` serving `[start, end_inclusive]` out of `total_size`.
    Partial {
        /// Chunk payload.
        data: Bytes,
        /// Inclusive start offset.
        start: u64,
        /// Inclusive end offset.
        end_inclusive: u64,
        /// Total asset size in bytes.
        total_size: u64,
        /// Validator `ETag`, when provided.
        etag: Option<String>,
    },
    /// `200 OK` full restart (for example when `If-Range` did not match a replaced file).
    FullRestart {
        /// Full asset payload starting at byte `0`.
        data: Bytes,
        /// Total asset size in bytes.
        total_size: u64,
        /// Updated validator `ETag`, when provided.
        etag: Option<String>,
    },
    /// `416 Range Not Satisfiable` indicating offset lies past end of file.
    Unsatisfiable {
        /// Current total asset size parsed from `Content-Range: bytes */total`, when present.
        total_size: Option<u64>,
    },
}

/// Parse an RFC 9110 `Content-Range: bytes start-end/total` header.
///
/// # Errors
/// Returns `http.range_invalid` on malformed syntax.
pub fn parse_content_range(raw: &str) -> Fallible<(u64, u64, u64)> {
    let rest = raw.trim().strip_prefix("bytes ").ok_or_else(|| {
        Box::new(ClientFailure::new(
            failures::RANGE_INVALID,
            RecoveryKind::Internal,
            "Content-Range header does not use bytes unit.",
        ))
    })?;
    let (span, total_str) = rest.split_once('/').ok_or_else(|| {
        Box::new(ClientFailure::new(
            failures::RANGE_INVALID,
            RecoveryKind::Internal,
            "Content-Range header missing total separator.",
        ))
    })?;
    let (start_str, end_str) = span.split_once('-').ok_or_else(|| {
        Box::new(ClientFailure::new(
            failures::RANGE_INVALID,
            RecoveryKind::Internal,
            "Content-Range header missing byte span.",
        ))
    })?;
    let parse_u64 = |s: &str| {
        s.parse::<u64>().map_err(|_| {
            Box::new(ClientFailure::new(
                failures::RANGE_INVALID,
                RecoveryKind::Internal,
                "Invalid integer in Content-Range header.",
            ))
        })
    };
    let start = parse_u64(start_str)?;
    let end = parse_u64(end_str)?;
    let total = parse_u64(total_str)?;
    if end < start || total == 0 || end >= total {
        return Err(Box::new(ClientFailure::new(
            failures::RANGE_INVALID,
            RecoveryKind::Internal,
            "Content-Range bounds are inconsistent.",
        )));
    }
    Ok((start, end, total))
}

pub(super) fn parse_unsatisfiable_total(raw: &str) -> Option<u64> {
    raw.trim().strip_prefix("bytes */")?.parse::<u64>().ok()
}
