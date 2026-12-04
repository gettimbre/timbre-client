//! Validation for dotted `<crate>.<snake_case>` identifiers.

/// Returns `true` when `name` is two lowercase ASCII snake-case segments joined
/// by a single `.`.
pub(crate) const fn is_valid(name: &str) -> bool {
    let mut rest = name.as_bytes();
    let mut seen_dot = false;
    let mut at_start = true;
    while let [byte, tail @ ..] = rest {
        if *byte == b'.' {
            if at_start || seen_dot {
                return false;
            }
            seen_dot = true;
            at_start = true;
        } else if at_start {
            if !byte.is_ascii_lowercase() {
                return false;
            }
            at_start = false;
        } else if !is_tail_byte(*byte) {
            return false;
        }
        rest = tail;
    }
    seen_dot && !at_start
}

const fn is_tail_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
}

/// The `<crate>` prefix of a valid `<crate>.<name>` string.
pub(crate) fn prefix_of(name: &'static str) -> &'static str {
    name.split_once('.').map_or(name, |(prefix, _)| prefix)
}
