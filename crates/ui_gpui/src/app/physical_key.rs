//! Chord keys by physical position.
//!
//! gpui 0.2.2 on Windows names a key with the active layout's character
//! (`MapVirtualKeyW(.., MAPVK_VK_TO_CHAR)`) and does not expose the virtual
//! key code, so under the Russian layout Ctrl+A arrives as the Cyrillic Ef
//! (`key == "\u{0424}"`). Chords are matched on the US key at the same
//! position instead.

/// Cyrillic letters of the JCUKEN layouts and the US key at their position.
const JCUKEN: [(char, char); 37] = [
    ('\u{0439}', 'q'),
    ('\u{0446}', 'w'),
    ('\u{0443}', 'e'),
    ('\u{043a}', 'r'),
    ('\u{0435}', 't'),
    ('\u{043d}', 'y'),
    ('\u{0433}', 'u'),
    ('\u{0448}', 'i'),
    ('\u{0449}', 'o'),
    ('\u{0437}', 'p'),
    ('\u{0445}', '['),
    ('\u{044a}', ']'),
    ('\u{0444}', 'a'),
    ('\u{044b}', 's'),
    ('\u{0432}', 'd'),
    ('\u{0430}', 'f'),
    ('\u{043f}', 'g'),
    ('\u{0440}', 'h'),
    ('\u{043e}', 'j'),
    ('\u{043b}', 'k'),
    ('\u{0434}', 'l'),
    ('\u{0436}', ';'),
    ('\u{044d}', '\''),
    ('\u{044f}', 'z'),
    ('\u{0447}', 'x'),
    ('\u{0441}', 'c'),
    ('\u{043c}', 'v'),
    ('\u{0438}', 'b'),
    ('\u{0442}', 'n'),
    ('\u{044c}', 'm'),
    ('\u{0431}', ','),
    ('\u{044e}', '.'),
    ('\u{0451}', '`'),
    // Ukrainian letters where the Russian layout has another one.
    ('\u{0456}', 's'),
    ('\u{0457}', ']'),
    ('\u{0454}', '\''),
    ('\u{0491}', '`'),
];

/// The lowercase US key at the position of `key`, or `None` for named keys
/// such as `"left"` and for characters of other layouts.
pub fn us_key(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if ch.is_ascii() {
        return Some(ch.to_ascii_lowercase());
    }
    let lower = ch.to_lowercase().next()?;
    JCUKEN
        .iter()
        .find(|(cyr, _)| *cyr == lower)
        .map(|(_, us)| *us)
}

/// Whether `key` sits where the US layout has `ascii`.
pub fn is_us_key(key: &str, ascii: char) -> bool {
    us_key(key) == Some(ascii.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_and_ukrainian_letters_map_to_their_us_position() {
        for (key, us) in [
            ("\u{0424}", 'a'),
            ("\u{0444}", 'a'),
            ("\u{0421}", 'c'),
            ("\u{041c}", 'v'),
            ("\u{0427}", 'x'),
            ("\u{041b}", 'k'),
            ("\u{0431}", ','),
            ("\u{0456}", 's'),
            ("A", 'a'),
            (",", ','),
        ] {
            assert_eq!(us_key(key), Some(us), "{key}");
        }
        assert_eq!(us_key("left"), None);
        assert_eq!(us_key(""), None);
        assert_eq!(us_key("\u{00e9}"), None);
        let mut seen: Vec<char> = JCUKEN.iter().map(|(cyr, _)| *cyr).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), JCUKEN.len());
    }
}
