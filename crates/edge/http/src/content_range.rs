//! RFC 9110 `Content-Range` parsing for ranged media responses.

use crate::events::failures;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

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

#[cfg(test)]
mod tests {
    use super::parse_content_range;

    #[test]
    fn parses_bytes_spans_and_rejects_inconsistent_ones() {
        assert_eq!(parse_content_range("bytes 0-3/10").ok(), Some((0, 3, 10)));
        assert_eq!(parse_content_range(" bytes 9-9/10 ").ok(), Some((9, 9, 10)));
        for bad in [
            "items 0-3/10",
            "bytes 0-3",
            "bytes 3/10",
            "bytes 4-3/10",
            "bytes 0-10/10",
            "bytes 0-0/0",
            "bytes x-3/10",
        ] {
            assert!(parse_content_range(bad).is_err(), "{bad}");
        }
    }
}
