//! Compact search projection and deterministic Cyrillic/diacritic text folding.

use crate::ids::TrackId;

/// Compact search projection kept in RAM for fast keystroke-to-paint lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchEntry {
    /// Target catalog track id.
    pub id: TrackId,
    /// Display title.
    pub title: String,
    /// Display artist name.
    pub artist: String,
    /// Display album title.
    pub album: String,
    /// Folded title used for matching.
    pub norm_title: String,
    /// Folded artist used for matching.
    pub norm_artist: String,
    /// Folded album used for matching.
    pub norm_album: String,
}

impl SearchEntry {
    /// Construct a projection entry by folding `title`, `artist`, and `album`.
    pub fn new(
        id: TrackId,
        title: impl Into<String>,
        artist: impl Into<String>,
        album: impl Into<String>,
    ) -> Self {
        let title = title.into();
        let artist = artist.into();
        let album = album.into();
        let norm_title = fold_text(&title);
        let norm_artist = fold_text(&artist);
        let norm_album = fold_text(&album);
        Self {
            id,
            title,
            artist,
            album,
            norm_title,
            norm_artist,
            norm_album,
        }
    }
}

/// Fold text for search matching: lowercase, skip Unicode combining marks,
/// fold Cyrillic `yo -> ye` and common Latin diacritics, and collapse
/// punctuation/whitespace.
pub fn fold_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for raw in input.chars() {
        if is_combining_mark(raw) {
            continue;
        }
        for ch in raw.to_lowercase() {
            if is_combining_mark(ch) {
                continue;
            }
            let folded = fold_char(ch);
            if folded.is_alphanumeric() {
                out.push(folded);
                prev_space = false;
            } else if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

const fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

const fn fold_char(ch: char) -> char {
    match ch {
        '\u{0451}' => '\u{0435}',
        '\u{00e0}'..='\u{00e5}' => 'a',
        '\u{00e7}' => 'c',
        '\u{00e8}'..='\u{00eb}' => 'e',
        '\u{00ec}'..='\u{00ef}' => 'i',
        '\u{00f1}' => 'n',
        '\u{00f2}'..='\u{00f6}' | '\u{00f8}' => 'o',
        '\u{00f9}'..='\u{00fc}' => 'u',
        '\u{00fd}' | '\u{00ff}' => 'y',
        other => other,
    }
}
