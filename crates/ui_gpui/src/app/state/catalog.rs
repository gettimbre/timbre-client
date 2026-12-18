//! Zero-clone `Arc`-backed catalog state with precomputed track sort orders,
//! filtered album index arrays, O(1) track lookup, and cached search results.

use crate::app::state::unified::UnifiedLibrary;
use crate::app::state::{AlbumFilter, SearchFilter, TrackSort};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use timbre_client_core::{SearchIndex, fold_text, suggest_tracks};
use timbre_client_kernel::{
    Album, AlbumId, AlbumSort, ArtId, Artist, FavoriteKind, LibraryRoot, PlaylistSummary,
    SearchEntry, Track, TrackId, album_sort_key, catalog_sort_key,
};

/// Pre-folded `(album_name, display_artist)` pairs aligned with catalog albums.
pub type FoldedAlbums = Arc<[(String, String)]>;

/// Precomputed Queue drawer row snapshot stored in [`CachedQueueRows`].
#[derive(Clone, Debug)]
pub struct QueueRowData {
    /// Visible queue index for jump/move/remove actions.
    pub q_idx: usize,
    /// Underlying track id for remote badge and live availability checks.
    pub track_id: TrackId,
    /// Track title (or raw id when metadata is still hydrating).
    pub title: String,
    /// Artist or album fallback subtitle.
    pub subtitle: String,
    /// Album id for cover fallback palette seeding.
    pub album_id: String,
    /// Album display name for placeholder monogram.
    pub album_title: String,
    /// Optional cover artwork id.
    pub art_id: Option<ArtId>,
    /// Track duration in milliseconds.
    pub dur_ms: u64,
}

/// Cached Queue drawer rows keyed by `(queue_generation, library_epoch)` so
/// rendering never re-clones track ids or rebuilds metadata maps per frame.
#[derive(Clone, Debug)]
pub struct CachedQueueRows {
    /// `QueueEngine::generation_id()` that produced these rows.
    pub queue_generation: u64,
    /// `CatalogState::library_epoch` when these rows were resolved.
    pub library_epoch: u64,
    /// Pre-built display rows in visible queue order.
    pub rows: Arc<[QueueRowData]>,
}

/// Cached search output keyed by `(query, filter, library_epoch)` so rendering
/// never re-runs search or text folding per frame.
#[derive(Clone, Debug)]
pub struct CachedSearch {
    /// Trimmed query string that produced these results.
    pub query: String,
    /// Active search scope or genre filter.
    pub filter: SearchFilter,
    /// Catalog epoch when these results were computed.
    pub library_epoch: u64,
    /// Ranked matching track entries.
    pub hits: Vec<SearchEntry>,
    /// Matching album cards (at most 8).
    pub albums: Vec<Album>,
}

/// Mirrored library catalog and derived O(1) lookup/sort indexes.
#[derive(Debug)]
pub struct CatalogState {
    /// Monotonically incremented whenever albums, tracks, or favorites change.
    pub library_epoch: u64,
    /// Active album sort order.
    pub album_sort: AlbumSort,
    /// Active filter tab in the Albums gallery (`All`, `Artwork`, `Coverless`).
    pub album_filter: AlbumFilter,
    /// Loaded library albums shared cheaply across virtualized list closures.
    pub albums: Arc<[Album]>,
    /// Pre-folded `(name, display_artist)` pairs aligned with [`Self::albums`].
    pub folded_albums: FoldedAlbums,
    /// Up to 5 sorted distinct genre tags derived from [`Self::albums`].
    pub genres: Arc<[String]>,
    /// Filtered indices into [`Self::albums`] for [`Self::album_filter`].
    pub filtered_album_indices: Arc<[u32]>,
    /// Loaded artists shared cheaply across virtualized list closures.
    pub artists: Arc<[Artist]>,
    /// Loaded mirrored tracks (canonical storage order).
    pub tracks: Arc<[Track]>,
    /// Active sort tab for the `Tracks` view.
    pub track_sort: TrackSort,
    /// Precomputed index orders into [`Self::tracks`] for each [`TrackSort`].
    pub track_orders: [Arc<[u32]>; 3],
    /// O(1) track id -> index into [`Self::tracks`].
    pub track_index: HashMap<TrackId, u32>,
    /// Starred albums.
    pub favorite_albums: Arc<[Album]>,
    /// Recently played albums ordered by most recent play.
    pub recent_albums: Arc<[Album]>,
    /// Starred tracks.
    pub favorite_tracks: Arc<[Track]>,
    /// Zero-allocation membership set of starred track ids.
    pub favorite_track_ids: HashSet<TrackId>,
    /// Zero-allocation membership set of starred album ids.
    pub favorite_album_ids: HashSet<AlbumId>,
    /// Committed offline track ids.
    pub offline_track_ids: HashSet<TrackId>,
    /// Loaded server playlists.
    pub playlists: Vec<PlaylistSummary>,
    /// Loaded multi-library folder roots.
    pub folder_roots: Vec<LibraryRoot>,
    /// Compact local search index.
    pub search_index: Arc<SearchIndex>,
    /// Memoized search matches for the current query/filter/epoch.
    pub cached_search: Option<CachedSearch>,
    /// Queue-hydrated track metadata (preferred over catalog lookup in Queue).
    pub queue_tracks: Vec<Track>,
    /// Memoized Queue drawer display rows for `(queue_generation, library_epoch)`.
    pub cached_queue_rows: Option<CachedQueueRows>,
    /// Deterministic seed controlling the Search idle suggested-tracks order.
    pub suggested_seed: u64,
    /// `library_epoch` when [`Self::suggested_track_ids`] was last generated.
    pub suggested_epoch: u64,
    /// Cached album-diverse track ids suggested when Search query is empty.
    pub suggested_track_ids: Vec<TrackId>,
    /// Merged online-first catalog rows and source filter indices.
    pub unified: UnifiedLibrary,
    /// Host library revision behind [`Self::unified`], `None` until the first
    /// refresh landed.
    pub library_revision: Option<u64>,
}

impl Default for CatalogState {
    fn default() -> Self {
        let empty_u32: Arc<[u32]> = Arc::from([]);
        Self {
            library_epoch: 0,
            album_sort: AlbumSort::Newest,
            album_filter: AlbumFilter::All,
            albums: Arc::from([]),
            folded_albums: Arc::from([]),
            genres: Arc::from([]),
            filtered_album_indices: Arc::clone(&empty_u32),
            artists: Arc::from([]),
            tracks: Arc::from([]),
            track_sort: TrackSort::RecentlyAdded,
            track_orders: [
                Arc::clone(&empty_u32),
                Arc::clone(&empty_u32),
                Arc::clone(&empty_u32),
            ],
            track_index: HashMap::new(),
            favorite_albums: Arc::from([]),
            recent_albums: Arc::from([]),
            favorite_tracks: Arc::from([]),
            favorite_track_ids: HashSet::new(),
            favorite_album_ids: HashSet::new(),
            offline_track_ids: HashSet::new(),
            playlists: Vec::new(),
            folder_roots: Vec::new(),
            search_index: Arc::new(SearchIndex::default()),
            cached_search: None,
            queue_tracks: Vec::new(),
            cached_queue_rows: None,
            suggested_seed: 1,
            suggested_epoch: u64::MAX,
            suggested_track_ids: Vec::new(),
            unified: UnifiedLibrary::default(),
            library_revision: None,
        }
    }
}

impl CatalogState {
    /// Swap in freshly merged rows, keeping the filters chosen meanwhile.
    pub fn replace_unified(&mut self, mut unified: UnifiedLibrary) {
        unified.source_filter = self.unified.source_filter.clone();
        unified.recompute_filters(self.album_filter, self.track_sort);
        self.unified = unified;
    }

    /// Replace albums and recompute derived genre tags, folded names, and
    /// filtered album indices.
    pub fn set_albums(&mut self, albums: Vec<Album>) {
        let (folded, genres) = build_album_derived(&albums);
        let filtered = compute_filtered_album_indices(&albums, self.album_filter);
        self.albums = Arc::from(albums);
        self.folded_albums = folded;
        self.genres = genres;
        self.filtered_album_indices = filtered;
        self.bump_epoch();
    }

    /// Update active album filter and recompute [`Self::filtered_album_indices`].
    pub fn set_album_filter(&mut self, filter: AlbumFilter) {
        if self.album_filter == filter {
            return;
        }
        self.album_filter = filter;
        self.filtered_album_indices = compute_filtered_album_indices(&self.albums, filter);
        self.unified.recompute_filters(filter, self.track_sort);
    }

    /// Populate favorite membership sets from raw `(FavoriteKind, String)` ids.
    pub fn set_favorite_ids(&mut self, ids: impl IntoIterator<Item = (FavoriteKind, String)>) {
        self.favorite_track_ids.clear();
        self.favorite_album_ids.clear();
        for (kind, raw) in ids {
            match kind {
                FavoriteKind::Track => {
                    if let Ok(tid) = TrackId::new(&raw) {
                        self.favorite_track_ids.insert(tid);
                    }
                }
                FavoriteKind::Album => {
                    if let Ok(aid) = AlbumId::new(&raw) {
                        self.favorite_album_ids.insert(aid);
                    }
                }
                FavoriteKind::Artist => {}
            }
        }
    }

    /// O(1) track membership check without String allocation.
    pub fn is_track_favorite(&self, id: &TrackId) -> bool {
        self.favorite_track_ids.contains(id)
    }

    /// O(1) album membership check without String allocation.
    pub fn is_album_favorite(&self, id: &AlbumId) -> bool {
        self.favorite_album_ids.contains(id)
    }

    /// O(1) lookup in the canonical track slice by [`TrackId`].
    pub fn track_by_id(&self, id: &TrackId) -> Option<&Track> {
        let idx = usize::try_from(*self.track_index.get(id)?).ok()?;
        self.tracks.get(idx)
    }

    /// Return the precomputed sort index array for [`Self::track_sort`].
    pub fn active_track_order(&self) -> &Arc<[u32]> {
        let [recent, title, artist] = &self.track_orders;
        match self.track_sort {
            TrackSort::RecentlyAdded => recent,
            TrackSort::Title => title,
            TrackSort::Artist => artist,
        }
    }

    /// Return the `display_pos`-th track under the active [`TrackSort`].
    pub fn sorted_track_at(&self, display_pos: usize) -> Option<&Track> {
        let raw_idx = usize::try_from(*self.active_track_order().get(display_pos)?).ok()?;
        self.tracks.get(raw_idx)
    }

    /// Return the `display_pos`-th album under [`Self::album_filter`].
    pub fn filtered_album_at(&self, display_pos: usize) -> Option<&Album> {
        let raw_idx = usize::try_from(*self.filtered_album_indices.get(display_pos)?).ok()?;
        self.albums.get(raw_idx)
    }

    /// Bump [`Self::library_epoch`] and invalidate cached search and queue views.
    pub fn bump_epoch(&mut self) {
        self.library_epoch = self.library_epoch.wrapping_add(1);
        self.cached_search = None;
        self.cached_queue_rows = None;
    }

    /// Ensure [`Self::suggested_track_ids`] is populated for the current catalog.
    pub fn ensure_suggested_tracks(&mut self) {
        if self.suggested_epoch == self.library_epoch
            && (!self.suggested_track_ids.is_empty() || self.tracks.is_empty())
        {
            return;
        }
        self.suggested_track_ids = suggest_tracks(&self.tracks, self.suggested_seed, 15);
        self.suggested_epoch = self.library_epoch;
    }

    /// Advance the suggestion seed and regenerate [`Self::suggested_track_ids`].
    pub fn refresh_suggested_tracks(&mut self) {
        self.suggested_seed = self.suggested_seed.wrapping_add(1).max(1);
        self.suggested_track_ids = suggest_tracks(&self.tracks, self.suggested_seed, 15);
        self.suggested_epoch = self.library_epoch;
    }
}

/// Precompute folded `(name, display_artist)` pairs and top-5 sorted genres.
pub fn build_album_derived(albums: &[Album]) -> (FoldedAlbums, Arc<[String]>) {
    let folded: Vec<(String, String)> = albums
        .iter()
        .map(|al| (fold_text(&al.name), fold_text(&al.display_artist)))
        .collect();
    let genres: Vec<String> = albums
        .iter()
        .flat_map(|al| al.genres.iter())
        .filter(|g| !g.trim().is_empty())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(5)
        .collect();
    (Arc::from(folded), Arc::from(genres))
}

/// Filter indices into `albums` matching `filter`.
pub fn compute_filtered_album_indices(albums: &[Album], filter: AlbumFilter) -> Arc<[u32]> {
    let indices: Vec<u32> = albums
        .iter()
        .enumerate()
        .filter(|(_, al)| match filter {
            AlbumFilter::All => true,
            AlbumFilter::Artwork => al.cover_art_id.is_some(),
            AlbumFilter::Coverless => al.cover_art_id.is_none(),
        })
        .filter_map(|(idx, _)| u32::try_from(idx).ok())
        .collect();
    Arc::from(indices)
}

/// Build an O(1) `TrackId -> index` lookup map for `tracks`.
pub fn build_track_index(tracks: &[Track]) -> HashMap<TrackId, u32> {
    let mut map = HashMap::with_capacity(tracks.len());
    for (idx, tr) in tracks.iter().enumerate() {
        if let Ok(pos) = u32::try_from(idx) {
            map.insert(tr.id.clone(), pos);
        }
    }
    map
}

/// Precompute all three [`TrackSort`] index orders off the UI thread using
/// `sort_by_cached_key` so tab switches are O(1) and zero-allocation.
pub fn build_track_sort_orders(tracks: &[Track], albums: &[Album]) -> [Arc<[u32]>; 3] {
    let base: Vec<u32> = (0..tracks.len())
        .filter_map(|i| u32::try_from(i).ok())
        .collect();

    let mut newest_albums: Vec<(&AlbumId, u64, (u8, String))> = albums
        .iter()
        .map(|a| (&a.id, a.created_at_ms, album_sort_key(a)))
        .collect();
    newest_albums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    let album_rank: HashMap<&AlbumId, usize> = newest_albums
        .into_iter()
        .enumerate()
        .map(|(rank, (id, _, _))| (id, rank))
        .collect();

    let mut recently_added = base.clone();
    recently_added.sort_by_cached_key(|&idx| {
        usize::try_from(idx)
            .ok()
            .and_then(|i| tracks.get(i))
            .map(|t| {
                (
                    album_rank.get(&t.album_id).copied().unwrap_or(usize::MAX),
                    Reverse(t.created_at_ms),
                    t.disc_number.unwrap_or(1),
                    t.track_number.unwrap_or(0),
                    catalog_sort_key(&t.title),
                )
            })
    });

    let mut by_title = base.clone();
    by_title.sort_by_cached_key(|&idx| {
        usize::try_from(idx)
            .ok()
            .and_then(|i| tracks.get(i))
            .map(|t| {
                (
                    catalog_sort_key(&t.title),
                    catalog_sort_key(&t.display_artist),
                )
            })
    });

    let mut by_artist = base;
    by_artist.sort_by_cached_key(|&idx| {
        usize::try_from(idx)
            .ok()
            .and_then(|i| tracks.get(i))
            .map(|t| {
                (
                    t.display_artist.trim().is_empty(),
                    catalog_sort_key(&t.display_artist),
                    catalog_sort_key(&t.album),
                    t.disc_number.unwrap_or(1),
                    t.track_number.unwrap_or(0),
                    catalog_sort_key(&t.title),
                )
            })
    });

    [
        Arc::from(recently_added),
        Arc::from(by_title),
        Arc::from(by_artist),
    ]
}
