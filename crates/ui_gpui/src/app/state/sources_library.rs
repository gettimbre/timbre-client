//! Typed provider library inside `Route::Sources`: the four collection tabs
//! (playlists, liked tracks, saved albums, followed artists) shown for
//! providers advertising `typed_collections`, offset paging, and where a
//! library item leads when clicked.

use super::remote::RemotePage;
use super::sources::SourcesUiState;
use std::time::Instant;
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{EntityKind, Page, PageQuery, ProviderCollectionKind, ProviderItem};

/// Items requested per library page.
pub const LIBRARY_PAGE: usize = 50;

/// Vertical slide distance of a tab switch, signed by direction.
pub const LIBRARY_TAB_SLIDE_PX: f32 = 10.0;

/// One tab of a typed provider library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LibraryTab {
    /// Own, liked, and generated playlists.
    #[default]
    Playlists,
    /// Liked tracks.
    LikedTracks,
    /// Saved albums.
    SavedAlbums,
    /// Followed artists.
    FollowedArtists,
}

impl LibraryTab {
    /// Tabs in display order.
    pub const ALL: [Self; 4] = [
        Self::Playlists,
        Self::LikedTracks,
        Self::SavedAlbums,
        Self::FollowedArtists,
    ];

    /// Segment label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Playlists => "Playlists",
            Self::LikedTracks => "Liked Tracks",
            Self::SavedAlbums => "Saved Albums",
            Self::FollowedArtists => "Followed Artists",
        }
    }

    /// Collection kind requested from the server.
    pub const fn kind(self) -> ProviderCollectionKind {
        match self {
            Self::Playlists => ProviderCollectionKind::Playlists,
            Self::LikedTracks => ProviderCollectionKind::LikedTracks,
            Self::SavedAlbums => ProviderCollectionKind::SavedAlbums,
            Self::FollowedArtists => ProviderCollectionKind::FollowedArtists,
        }
    }

    /// Position in [`Self::ALL`].
    pub const fn index(self) -> usize {
        match self {
            Self::Playlists => 0,
            Self::LikedTracks => 1,
            Self::SavedAlbums => 2,
            Self::FollowedArtists => 3,
        }
    }
}

/// Offset paging of the loaded collections list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryPaging {
    /// Whether the server reported another page.
    pub has_more: bool,
    /// Offset of the next page.
    pub next_offset: usize,
    /// `true` while a "Load more" page is in flight.
    pub loading_more: bool,
}

/// What clicking a library item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryOpen {
    /// Open the collection's track list (`collection_id` is the native id).
    Collection {
        /// Native collection id.
        collection_id: String,
        /// Heading of the opened list.
        title: String,
    },
    /// Open a provider album or artist page.
    Page(RemotePage),
    /// Play the track.
    Play,
}

impl SourcesUiState {
    /// Whether `provider` shows the tabbed library.
    pub fn has_typed_library(&self, provider: &str) -> bool {
        self.supports(provider, capability::TYPED_COLLECTIONS)
    }

    /// Kind to request for the selected provider; `None` keeps the plain
    /// untyped collections route.
    pub fn active_collection_kind(&self) -> Option<ProviderCollectionKind> {
        let provider = self.selected_provider.as_deref()?;
        self.has_typed_library(provider)
            .then_some(self.library_tab.kind())
    }

    /// Select `tab`, dropping the loaded list and any open collection.
    /// Returns the signed slide offset, or `None` when `tab` is already shown.
    pub fn switch_library_tab(&mut self, tab: LibraryTab) -> Option<f32> {
        if self.library_tab == tab && self.selected_collection.is_none() {
            return None;
        }
        let dy = if tab.index() >= self.library_tab.index() {
            LIBRARY_TAB_SLIDE_PX
        } else {
            -LIBRARY_TAB_SLIDE_PX
        };
        self.library_tab = tab;
        self.selected_collection = None;
        self.collection_items.clear();
        self.reset_library_list();
        Some(dy)
    }

    /// Clear the loaded list and its paging cursor.
    pub fn reset_library_list(&mut self) {
        self.collections.clear();
        self.library_paging = LibraryPaging::default();
    }

    /// Start a fresh list load; returns the request sequence.
    pub fn begin_collections_load(&mut self, now: Instant) -> u64 {
        self.collections_seq = self.collections_seq.wrapping_add(1);
        self.loading_collections = true;
        self.loading_collections_since = Some(now);
        self.library_paging.loading_more = false;
        self.collections_seq
    }

    /// Start loading the next page; `None` when nothing more exists or a
    /// load is already running.
    pub fn begin_load_more(&mut self) -> Option<(u64, PageQuery)> {
        let paging = self.library_paging;
        if !paging.has_more || paging.loading_more || self.loading_collections {
            return None;
        }
        self.collections_seq = self.collections_seq.wrapping_add(1);
        self.library_paging.loading_more = true;
        Some((
            self.collections_seq,
            PageQuery {
                offset: Some(paging.next_offset),
                limit: Some(LIBRARY_PAGE),
                cursor: None,
            },
        ))
    }

    /// Apply a list page for request `seq`; stale pages return `false`.
    /// Appended pages skip ids already shown since offset paging can overlap.
    pub fn apply_collections_page(
        &mut self,
        seq: u64,
        page: Page<ProviderItem>,
        append: bool,
    ) -> bool {
        if seq != self.collections_seq {
            return false;
        }
        self.loading_collections = false;
        self.loading_collections_since = None;
        self.library_paging.loading_more = false;
        self.library_paging = LibraryPaging {
            has_more: page.has_more,
            next_offset: page.offset.saturating_add(page.items.len()),
            loading_more: false,
        };
        if append {
            for item in page.items {
                if !self.collections.iter().any(|c| c.id == item.id) {
                    self.collections.push(item);
                }
            }
        } else {
            self.collections = page.items;
        }
        true
    }

    /// A list request `seq` failed; returns `false` when it was stale.
    pub fn fail_collections_load(&mut self, seq: u64) -> bool {
        if seq != self.collections_seq {
            return false;
        }
        self.loading_collections = false;
        self.loading_collections_since = None;
        self.library_paging.loading_more = false;
        true
    }

    /// Where clicking `item` in the library leads.
    pub fn library_open(&self, item: &ProviderItem) -> Option<LibraryOpen> {
        if item.kind == EntityKind::Playlist {
            return Some(LibraryOpen::Collection {
                collection_id: item
                    .id
                    .split_once('~')
                    .map_or_else(|| item.id.clone(), |(_, native)| native.to_owned()),
                title: item.title.clone(),
            });
        }
        if let Some(page) = self.item_page(item) {
            return Some(LibraryOpen::Page(page));
        }
        match item.kind {
            EntityKind::Track => Some(LibraryOpen::Play),
            EntityKind::Artist => None,
            _ => Some(LibraryOpen::Collection {
                collection_id: item
                    .id
                    .split_once('~')
                    .map_or_else(|| item.id.clone(), |(_, native)| native.to_owned()),
                title: item.title.clone(),
            }),
        }
    }
}
