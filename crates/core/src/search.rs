//! Compact in-memory track search index with Cyrillic/diacritic/punctuation
//! folding and deterministic bounded top-K ranking.

use timbre_client_kernel::TrackId;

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

/// Ranked search result returned by [`SearchIndex::search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit<'a> {
    /// Matched projection entry.
    pub entry: &'a SearchEntry,
    /// Deterministic relevance score (higher ranks first).
    pub score: u32,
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

/// In-memory ranked track search index.
#[derive(Clone, Debug, Default)]
pub struct SearchIndex {
    entries: Vec<SearchEntry>,
}

impl SearchIndex {
    /// Create a search index from pre-built entries.
    pub fn new(entries: Vec<SearchEntry>) -> Self {
        Self { entries }
    }

    /// Insert or append an entry to the index.
    pub fn push(&mut self, entry: SearchEntry) {
        self.entries.push(entry);
    }

    /// Number of indexed tracks.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the index has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Query the index and return at most `limit` deterministically ranked hits.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit<'_>> {
        if limit == 0 {
            return Vec::new();
        }
        let folded = fold_text(query);
        if folded.is_empty() {
            return Vec::new();
        }
        let terms: Vec<&str> = folded.split(' ').collect();
        let mut hits: Vec<SearchHit<'_>> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let score = score_entry(entry, &folded, &terms);
                (score > 0).then_some(SearchHit { entry, score })
            })
            .collect();

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.entry.norm_title.cmp(&b.entry.norm_title))
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        hits.truncate(limit);
        hits
    }
}

fn score_entry(entry: &SearchEntry, query: &str, terms: &[&str]) -> u32 {
    let mut best = score_field(&entry.norm_title, query, 1_000, 800, 650, 420);
    best = best.max(score_field(&entry.norm_artist, query, 760, 620, 520, 320));
    best = best.max(score_field(&entry.norm_album, query, 680, 540, 460, 260));
    if best > 0 {
        return best;
    }
    if terms.len() > 1 {
        let all_match = terms.iter().all(|term| {
            entry.norm_title.contains(term)
                || entry.norm_artist.contains(term)
                || entry.norm_album.contains(term)
        });
        if all_match {
            return 200;
        }
    }
    0
}

fn score_field(
    field: &str,
    query: &str,
    exact: u32,
    prefix: u32,
    word_prefix: u32,
    substring: u32,
) -> u32 {
    if field.is_empty() {
        return 0;
    }
    if field == query {
        return exact;
    }
    if field.starts_with(query) {
        return prefix;
    }
    if field.split(' ').any(|word| word.starts_with(query)) {
        return word_prefix;
    }
    if field.contains(query) {
        return substring;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> TrackId {
        TrackId::new(raw).unwrap()
    }

    #[test]
    fn folds_cyrillic_yo_nfd_combining_marks_and_ranks_exact_and_prefix_above_substring() {
        assert_eq!(fold_text("Звёздный — Мост!"), fold_text("звездный мост"));
        assert_eq!(fold_text("Зве\u{0308}здный"), "звездный");
        assert_eq!(fold_text("Café... Déjà-Vu"), "cafe deja vu");
        assert_eq!(fold_text("De\u{0301}ja\u{0300}"), "deja");

        let index = SearchIndex::new(vec![
            SearchEntry::new(id("t1"), "Eternal Blue", "Spiritbox", "Eternal Blue"),
            SearchEntry::new(id("t2"), "Blue", "A Perfect Circle", "Thirteenth Step"),
            SearchEntry::new(id("t3"), "Bluebird", "Beach House", "Depression Cherry"),
            SearchEntry::new(id("t4"), "Subblue Echo", "Mono", "Echoes"),
            SearchEntry::new(id("t5"), "Звёздный Мост", "Кино и Космос", "Ночной Эфир"),
        ]);

        let hits = index.search("blue", 3);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].entry.id, id("t2"));
        assert_eq!(hits[1].entry.id, id("t3"));
        assert_eq!(hits[2].entry.id, id("t1"));

        let cyrillic = index.search("звездный", 5);
        assert_eq!(cyrillic.len(), 1);
        assert_eq!(cyrillic[0].entry.id, id("t5"));
    }
}
