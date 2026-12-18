//! Unified online-first catalog row model merging local mirror records and
//! cached provider library items using index arrays for virtualized lists.

use crate::app::state::unified_order::build_unified_track_orders;
use crate::app::state::{AlbumFilter, TrackSort};
use crate::app::tracks_window_range;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use timbre_client_kernel::{Album, Artist, PlaylistSummary, ProviderItem, Track};

/// Active source filter chip shared across Tracks, Albums, Artists, and Playlists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SourceFilter {
    /// Show rows from every source.
    #[default]
    All,
    /// Show rows from the local Timbre mirror only.
    Local,
    /// Show rows belonging to one linked provider id.
    Provider(String),
}

impl SourceFilter {
    /// Whether a row with `provider` (`None` for local) matches this filter.
    #[must_use]
    pub fn matches(&self, provider: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Local => provider.is_none(),
            Self::Provider(target) => provider == Some(target.as_str()),
        }
    }
}

/// One unified row in Tracks, Albums, Artists, or Playlists.
#[derive(Clone, Debug)]
pub enum CatalogRow<T> {
    /// Row backed by the local Timbre SQLite mirror (no source badge).
    Local(T),
    /// Row backed by a cached provider library item (carries source badge).
    Remote(Box<ProviderItem>),
}

impl<T> CatalogRow<T> {
    /// Owning provider id extracted from `<provider>~<native>`, or `None` for local rows.
    #[must_use]
    pub fn provider_id(&self) -> Option<&str> {
        match self {
            Self::Local(_) => None,
            Self::Remote(item) => item.id.split_once('~').map(|(p, _)| p),
        }
    }
}

impl CatalogRow<Track> {
    /// Canonical id used for exact-id deduplication.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Local(t) => t.id.as_str(),
            Self::Remote(i) => i.id.as_str(),
        }
    }
    /// Sort title.
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Local(t) => t.title.as_str(),
            Self::Remote(i) => i.title.as_str(),
        }
    }
    /// Display artist name.
    #[must_use]
    pub fn artist_name(&self) -> &str {
        match self {
            Self::Local(t) => t.display_artist.as_str(),
            Self::Remote(i) => i.artists.first().map_or("", |a| a.name.as_str()),
        }
    }
}

impl CatalogRow<Album> {
    /// Whether this album row carries artwork.
    #[must_use]
    pub fn has_art(&self) -> bool {
        match self {
            Self::Local(a) => a.cover_art_id.is_some(),
            Self::Remote(i) => i.art_id.is_some(),
        }
    }
}

impl CatalogRow<Artist> {
    /// Display name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Local(a) => a.name.as_str(),
            Self::Remote(i) => i.title.as_str(),
        }
    }
}

impl CatalogRow<PlaylistSummary> {
    /// Display title.
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Local(p) => p.name.as_str(),
            Self::Remote(i) => i.title.as_str(),
        }
    }
}

/// Unified online-first catalog slices and derived index arrays.
#[derive(Debug)]
pub struct UnifiedLibrary {
    /// Active source filter chip across all four library screens.
    pub source_filter: SourceFilter,
    /// Merged local + provider liked tracks (deduplicated by exact id only).
    pub tracks: Arc<[CatalogRow<Track>]>,
    /// Precomputed index orders into [`Self::tracks`] matching [`TrackSort`].
    pub track_orders: [Arc<[u32]>; 3],
    /// Filtered indices into [`Self::tracks`] for the active sort and source chip.
    pub filtered_track_indices: Arc<[u32]>,
    /// Merged local + provider saved albums (deduplicated by exact id only).
    pub albums: Arc<[CatalogRow<Album>]>,
    /// Filtered indices into [`Self::albums`].
    pub filtered_album_indices: Arc<[u32]>,
    /// Merged local + provider followed artists (deduplicated by exact id only).
    pub artists: Arc<[CatalogRow<Artist>]>,
    /// Filtered indices into [`Self::artists`].
    pub filtered_artist_indices: Arc<[u32]>,
    /// Merged Timbre + provider playlists (deduplicated by exact id only).
    pub playlists: Arc<[CatalogRow<PlaylistSummary>]>,
    /// Filtered indices into [`Self::playlists`].
    pub filtered_playlist_indices: Arc<[u32]>,
    /// True when the local mirror contains at least one row of any kind.
    pub has_local_rows: bool,
    /// Distinct provider ids present across the cached provider library rows.
    pub provider_ids: BTreeSet<String>,
}

impl Default for UnifiedLibrary {
    fn default() -> Self {
        let empty: Arc<[u32]> = Arc::from([]);
        Self {
            source_filter: SourceFilter::All,
            tracks: Arc::from([]),
            track_orders: [Arc::clone(&empty), Arc::clone(&empty), Arc::clone(&empty)],
            filtered_track_indices: Arc::clone(&empty),
            albums: Arc::from([]),
            filtered_album_indices: Arc::clone(&empty),
            artists: Arc::from([]),
            filtered_artist_indices: Arc::clone(&empty),
            playlists: Arc::from([]),
            filtered_playlist_indices: empty,
            has_local_rows: false,
            provider_ids: BTreeSet::new(),
        }
    }
}

/// Inputs required to assemble a [`UnifiedLibrary`] snapshot off the UI thread.
#[derive(Default)]
pub struct UnifiedInputs<'a> {
    pub local_tracks: &'a [Track],
    /// "Recently added" order of `local_tracks`.
    pub local_recent: &'a [u32],
    pub remote_tracks: &'a [ProviderItem],
    pub local_albums: &'a [Album],
    pub remote_albums: &'a [ProviderItem],
    pub local_artists: &'a [Artist],
    pub remote_artists: &'a [ProviderItem],
    pub local_playlists: &'a [PlaylistSummary],
    pub remote_playlists: &'a [ProviderItem],
    pub album_filter: AlbumFilter,
    pub track_sort: TrackSort,
    pub source_filter: SourceFilter,
}

impl UnifiedLibrary {
    /// Merge local mirror slices with cached provider library rows, deduplicating
    /// strictly by exact id so the same release on two providers stays two rows.
    #[must_use]
    pub fn build(inputs: UnifiedInputs<'_>) -> Self {
        let has_local_rows = !inputs.local_tracks.is_empty()
            || !inputs.local_albums.is_empty()
            || !inputs.local_artists.is_empty()
            || !inputs.local_playlists.is_empty();

        let mut provider_ids = BTreeSet::new();
        let tracks = merge_exact(
            inputs.local_tracks,
            inputs.remote_tracks,
            |t| t.id.as_str(),
            &mut provider_ids,
        );
        let albums = merge_exact(
            inputs.local_albums,
            inputs.remote_albums,
            |a| a.id.as_str(),
            &mut provider_ids,
        );
        let artists = merge_exact(
            inputs.local_artists,
            inputs.remote_artists,
            |a| a.id.as_str(),
            &mut provider_ids,
        );
        let playlists = merge_exact(
            inputs.local_playlists,
            inputs.remote_playlists,
            |p| p.id.as_str(),
            &mut provider_ids,
        );

        let track_orders = build_unified_track_orders(&tracks, inputs.local_recent);
        let mut lib = Self {
            source_filter: inputs.source_filter,
            tracks: Arc::from(tracks),
            track_orders,
            filtered_track_indices: Arc::from([]),
            albums: Arc::from(albums),
            filtered_album_indices: Arc::from([]),
            artists: Arc::from(artists),
            filtered_artist_indices: Arc::from([]),
            playlists: Arc::from(playlists),
            filtered_playlist_indices: Arc::from([]),
            has_local_rows,
            provider_ids,
        };
        lib.recompute_filters(inputs.album_filter, inputs.track_sort);
        lib
    }

    /// Update the active source filter and recompute index arrays in place.
    pub fn set_source_filter(
        &mut self,
        filter: SourceFilter,
        album_filter: AlbumFilter,
        track_sort: TrackSort,
    ) {
        if self.source_filter == filter {
            return;
        }
        self.source_filter = filter;
        self.recompute_filters(album_filter, track_sort);
    }

    /// The chips are hidden with one source left, so a filter for a source
    /// that went away could not be switched off.
    fn drop_missing_source(&mut self) {
        let present = match &self.source_filter {
            SourceFilter::All => true,
            SourceFilter::Local => self.has_local_rows,
            SourceFilter::Provider(id) => self.provider_ids.contains(id),
        };
        if !present {
            self.source_filter = SourceFilter::All;
        }
    }

    /// Up to 500 rows around `display_idx` as the Tracks list shows them, and
    /// the position of that row among them.
    #[must_use]
    pub fn tracks_around(&self, display_idx: usize) -> (Vec<CatalogRow<Track>>, usize) {
        let shown = &self.filtered_track_indices;
        let (start, end, start_at) = tracks_window_range(display_idx, shown.len());
        let rows = shown
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .filter_map(|&i| self.tracks.get(usize::try_from(i).ok()?).cloned())
            .collect();
        (rows, start_at)
    }

    /// Recompute all four filtered index arrays from the current rows and filters.
    pub fn recompute_filters(&mut self, album_filter: AlbumFilter, track_sort: TrackSort) {
        self.drop_missing_source();
        let order = self.order_for(track_sort);
        self.filtered_track_indices = Arc::from(
            order
                .iter()
                .copied()
                .filter(|&idx| {
                    usize::try_from(idx)
                        .ok()
                        .and_then(|i| self.tracks.get(i))
                        .is_some_and(|r| self.source_filter.matches(r.provider_id()))
                })
                .collect::<Vec<_>>(),
        );
        self.filtered_album_indices = Arc::from(
            self.albums
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    self.source_filter.matches(r.provider_id())
                        && match album_filter {
                            AlbumFilter::All => true,
                            AlbumFilter::Artwork => r.has_art(),
                            AlbumFilter::Coverless => !r.has_art(),
                        }
                })
                .filter_map(|(i, _)| u32::try_from(i).ok())
                .collect::<Vec<_>>(),
        );
        self.filtered_artist_indices = filter_rows(&self.artists, &self.source_filter);
        self.filtered_playlist_indices = filter_rows(&self.playlists, &self.source_filter);
    }

    /// Return the precomputed sort order for `track_sort`.
    #[must_use]
    pub fn order_for(&self, track_sort: TrackSort) -> &Arc<[u32]> {
        let [recent, title, artist] = &self.track_orders;
        match track_sort {
            TrackSort::RecentlyAdded => recent,
            TrackSort::Title => title,
            TrackSort::Artist => artist,
        }
    }

    /// Build filter chips (`All`, `Local`, then each linked provider).
    /// Returns an empty list when zero or one source exists.
    #[must_use]
    pub fn filter_chips(&self, label_for: impl Fn(&str) -> String) -> Vec<(SourceFilter, String)> {
        let source_count = usize::from(self.has_local_rows) + self.provider_ids.len();
        if source_count <= 1 {
            return Vec::new();
        }
        let mut chips = Vec::with_capacity(source_count + 1);
        chips.push((SourceFilter::All, "All".to_owned()));
        if self.has_local_rows {
            chips.push((SourceFilter::Local, "Local".to_owned()));
        }
        for pid in &self.provider_ids {
            chips.push((SourceFilter::Provider(pid.clone()), label_for(pid)));
        }
        chips
    }
}

fn merge_exact<T: Clone>(
    local: &[T],
    remote: &[ProviderItem],
    local_id: impl Fn(&T) -> &str,
    providers: &mut BTreeSet<String>,
) -> Vec<CatalogRow<T>> {
    let mut seen: HashSet<String> = HashSet::with_capacity(local.len() + remote.len());
    let mut out = Vec::with_capacity(local.len() + remote.len());
    for row in local {
        let id = local_id(row);
        if seen.insert(id.to_owned()) {
            out.push(CatalogRow::Local(row.clone()));
        }
    }
    for item in remote {
        if seen.insert(item.id.clone()) {
            if let Some((provider, _)) = item.id.split_once('~')
                && !provider.is_empty()
            {
                providers.insert(provider.to_owned());
            }
            out.push(CatalogRow::Remote(Box::new(item.clone())));
        }
    }
    out
}

fn filter_rows<T>(rows: &[CatalogRow<T>], filter: &SourceFilter) -> Arc<[u32]> {
    Arc::from(
        rows.iter()
            .enumerate()
            .filter(|(_, r)| filter.matches(r.provider_id()))
            .filter_map(|(i, _)| u32::try_from(i).ok())
            .collect::<Vec<_>>(),
    )
}
