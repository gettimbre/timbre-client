//! Compact in-memory track search index with deterministic bounded top-K ranking.

use std::collections::BTreeMap;
pub use timbre_client_kernel::{SearchEntry, Track, TrackId, fold_text};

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

/// Deterministically pick up to `limit` album-diverse suggested track ids from
/// `tracks` using `seed`, favoring albums with cover artwork first so the
/// Search landing view displays varied visual suggestions immediately.
pub fn suggest_tracks(tracks: &[Track], seed: u64, limit: usize) -> Vec<TrackId> {
    if tracks.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut album_map: BTreeMap<&str, usize> = BTreeMap::new();
    let mut with_art: Vec<Vec<usize>> = Vec::new();
    let mut without_art: Vec<Vec<usize>> = Vec::new();
    let mut group_has_art: Vec<bool> = Vec::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();

    for (idx, track) in tracks.iter().enumerate() {
        let key = track.album_id.as_str();
        let group_idx = if let Some(&existing) = album_map.get(key) {
            existing
        } else {
            let next = groups.len();
            album_map.insert(key, next);
            groups.push(Vec::new());
            group_has_art.push(false);
            next
        };
        if let Some(bucket) = groups.get_mut(group_idx) {
            bucket.push(idx);
        }
        if track.cover_art_id.is_some()
            && let Some(flag) = group_has_art.get_mut(group_idx)
        {
            *flag = true;
        }
    }

    for (bucket, has_art) in groups.into_iter().zip(group_has_art) {
        if has_art {
            with_art.push(bucket);
        } else {
            without_art.push(bucket);
        }
    }

    let mut rng = seed ^ 0x9e37_79b9_7f4a_7c15;
    if rng == 0 {
        rng = 0x517c_c1b7_2722_0a95;
    }
    shuffle_with_seed(&mut with_art, &mut rng);
    shuffle_with_seed(&mut without_art, &mut rng);
    with_art.append(&mut without_art);
    for bucket in &mut with_art {
        shuffle_with_seed(bucket, &mut rng);
    }

    let cap = limit.min(tracks.len());
    let mut out = Vec::with_capacity(cap);
    let mut round = 0_usize;
    while out.len() < cap {
        let mut added = false;
        for bucket in &with_art {
            if let Some(&track_idx) = bucket.get(round)
                && let Some(track) = tracks.get(track_idx)
            {
                out.push(track.id.clone());
                added = true;
                if out.len() == cap {
                    break;
                }
            }
        }
        if !added {
            break;
        }
        round += 1;
    }
    out
}

fn next_xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn shuffle_with_seed<T>(slice: &mut [T], state: &mut u64) {
    for i in (1..slice.len()).rev() {
        let span = u64::try_from(i + 1).unwrap_or(1);
        let j = usize::try_from(next_xorshift64(state) % span).unwrap_or(0);
        slice.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_kernel::{AlbumId, ArtId, ReplayGain};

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

    fn make_track(id_raw: &str, album_raw: &str, has_art: bool) -> Track {
        Track {
            id: id(id_raw),
            title: format!("Song {id_raw}"),
            sort_name: None,
            album_id: AlbumId::new(album_raw).unwrap(),
            album: format!("Album {album_raw}"),
            display_artist: "Artist".to_owned(),
            display_album_artist: "Artist".to_owned(),
            display_composer: String::new(),
            credits: Vec::new(),
            track_number: Some(1),
            disc_number: Some(1),
            year: Some(2024),
            genres: Vec::new(),
            musicbrainz_id: None,
            isrc: Vec::new(),
            moods: Vec::new(),
            bpm: None,
            comment: None,
            media_type: None,
            explicit_status: None,
            movements: Vec::new(),
            groupings: Vec::new(),
            works: Vec::new(),
            show_movement: None,
            replay_gain: ReplayGain::default(),
            cover_art_id: has_art.then(|| ArtId::new(format!("art-{album_raw}")).unwrap()),
            duration_ms: 180_000,
            size: 10_000_000,
            bitrate_kbps: Some(320),
            sample_rate: Some(44_100),
            channels: Some(2),
            bit_depth: Some(16),
            suffix: "flac".to_owned(),
            container: Some("flac".to_owned()),
            codec: Some("flac".to_owned()),
            validator: None,
            created_at_ms: 1,
        }
    }

    #[test]
    fn suggest_tracks_is_deterministic_album_diverse_and_prefers_cover_art() {
        assert_eq!(suggest_tracks(&[], 42, 15), Vec::new());

        let mut tracks = Vec::new();
        for al in 0..10_u32 {
            let has_art = al < 6;
            for tr in 0..3_u32 {
                tracks.push(make_track(
                    &format!("t-{al}-{tr}"),
                    &format!("al-{al}"),
                    has_art,
                ));
            }
        }

        let first = suggest_tracks(&tracks, 7, 10);
        let repeat = suggest_tracks(&tracks, 7, 10);
        let other_seed = suggest_tracks(&tracks, 8, 10);
        assert_eq!(first, repeat);
        assert_ne!(first, other_seed);
        assert_eq!(first.len(), 10);

        // One track per distinct album across all 10 albums on the first pass.
        let mut seen_albums = std::collections::HashSet::new();
        for tid in &first {
            let track = tracks.iter().find(|t| &t.id == tid).unwrap();
            assert!(seen_albums.insert(track.album_id.clone()));
        }
        // First 6 picks come from the 6 albums with cover art.
        for tid in &first[..6] {
            let track = tracks.iter().find(|t| &t.id == tid).unwrap();
            assert!(track.cover_art_id.is_some());
        }
    }
}
