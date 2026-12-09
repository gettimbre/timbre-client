//! Shared catalog alphabetical sort-key normalization across kernel, SQLite
//! mirror browse queries, and desktop library view sorts.

use crate::model::Album;

/// Compute a deterministic album title sort key honoring `order_name` when present.
pub fn album_sort_key(album: &Album) -> (u8, String) {
    let source = if album.order_name.is_empty() {
        album.name.as_str()
    } else {
        album.order_name.as_str()
    };
    catalog_sort_key(source)
}

/// Compute a deterministic `(bucket, normalized)` browse sort key for artist,
/// album, and track names:
///
/// 1. Fold `$` to `s` so stylized names (`$uicideboy$`, `A$AP`, `Ty Dolla $ign`)
///    alphabetize cleanly.
/// 2. Strip leading non-alphanumeric characters and trim whitespace, then lowercase.
/// 3. Assign bucket `0` for alphabetic initials, `1` for numeric initials (sorted
///    after `Z`), and `2` when only punctuation remains (`........`, `!`).
pub fn catalog_sort_key(name: &str) -> (u8, String) {
    let folded_dollar = name.replace('$', "s");
    let stripped = folded_dollar
        .trim_start_matches(|ch: char| !ch.is_alphanumeric())
        .trim_end();
    if stripped.is_empty() {
        return (2, name.trim().to_lowercase());
    }
    let lowered = stripped.to_lowercase();
    let bucket = match lowered.chars().next() {
        Some(ch) if ch.is_alphabetic() => 0,
        Some(ch) if ch.is_numeric() => 1,
        _ => 2,
    };
    (bucket, lowered)
}

#[cfg(test)]
mod tests {
    use super::catalog_sort_key;

    #[test]
    fn sorts_stylized_dollar_names_letters_digits_and_punctuation_buckets() {
        let mut names = vec![
            "!",
            "2Pac",
            "A$AP Rocky",
            "........",
            "\"Friends\"",
            "$uicideboy$",
            "#000000",
            "Ty Dolla $ign",
            "Radiohead",
        ];
        names.sort_by_key(|name| catalog_sort_key(name));
        assert_eq!(
            names,
            vec![
                "A$AP Rocky",
                "\"Friends\"",
                "Radiohead",
                "$uicideboy$",
                "Ty Dolla $ign",
                "#000000",
                "2Pac",
                "!",
                "........",
            ]
        );
    }
}
