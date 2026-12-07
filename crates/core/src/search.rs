//! Compact in-memory track search index with deterministic bounded top-K ranking.

pub use timbre_client_kernel::{SearchEntry, fold_text};

/// Ranked search result returned by [`SearchIndex::search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit<'a> {
    /// Matched projection entry.
    pub entry: &'a SearchEntry,
    /// Deterministic relevance score (higher ranks first).
    pub score: u32,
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

        if hits.len() > limit {
            hits.select_nth_unstable_by(limit, cmp_hit);
            hits.truncate(limit);
        }
        hits.sort_unstable_by(cmp_hit);
        hits
    }
}

fn cmp_hit(a: &SearchHit<'_>, b: &SearchHit<'_>) -> std::cmp::Ordering {
    b.score
        .cmp(&a.score)
        .then_with(|| a.entry.norm_title.cmp(&b.entry.norm_title))
        .then_with(|| a.entry.id.cmp(&b.entry.id))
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
    use timbre_client_kernel::TrackId;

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

    #[test]
    fn bounded_top_k_matches_full_sort_prefix_across_many_ties() {
        let mut entries = Vec::new();
        for idx in 0..80_u32 {
            let title = match idx % 4 {
                0 => format!("song {idx:02}"),
                1 => format!("a song {idx:02}"),
                2 => format!("mysong{idx:02}"),
                _ => format!("track {idx:02}"),
            };
            let artist = if idx % 4 == 3 {
                format!("song artist {idx:02}")
            } else {
                format!("band {idx:02}")
            };
            entries.push(SearchEntry::new(
                id(&format!("tr-{idx:03}")),
                &title,
                &artist,
                "Album",
            ));
        }
        let index = SearchIndex::new(entries);
        let full = index.search("song", 200);
        let top12 = index.search("song", 12);
        assert_eq!(top12.len(), 12);
        assert_eq!(top12, full[..12]);
    }
}
