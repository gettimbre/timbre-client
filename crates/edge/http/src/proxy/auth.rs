//! Percent-decoding and Base64 helpers for HTTP proxy `Proxy-Authorization`.

pub(super) fn percent_decode_bytes(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while let Some(&b) = bytes.get(idx) {
        if b == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(idx + 1), bytes.get(idx + 2))
            && let (Some(h), Some(l)) = (from_hex_digit(hi), from_hex_digit(lo))
        {
            out.push((h << 4) | l);
            idx += 3;
            continue;
        }
        out.push(b);
        idx += 1;
    }
    out
}

const fn from_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(super) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0);
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let idx = |shift: u32| usize::try_from((n >> shift) & 0x3f).unwrap_or(0);
        out.push(char::from(*TABLE.get(idx(18)).unwrap_or(&b'A')));
        out.push(char::from(*TABLE.get(idx(12)).unwrap_or(&b'A')));
        if chunk.len() > 1 {
            out.push(char::from(*TABLE.get(idx(6)).unwrap_or(&b'A')));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(*TABLE.get(idx(0)).unwrap_or(&b'A')));
        } else {
            out.push('=');
        }
    }
    out
}
