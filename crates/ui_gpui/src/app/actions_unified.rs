//! Keeps the merged library in step with background provider syncs, and plays
//! from it.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::app::state::unified::{CatalogRow, UnifiedInputs, UnifiedLibrary};
use crate::host::AppHost;
use gpui::Context;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use timbre_client_kernel::{Album, Artist, PlaylistSummary, ProviderCollectionKind, Track};

/// Cached provider rows of all four kinds.
pub(crate) struct RemoteRows {
    /// Read before the rows, so a write during the read triggers a reload.
    pub(crate) revision: u64,
    rows: [Vec<timbre_client_kernel::ProviderItem>; 4],
}

impl RemoteRows {
    pub(crate) fn load(host: &dyn AppHost) -> Self {
        let revision = host.library_revision();
        let rows = [
            ProviderCollectionKind::LikedTracks,
            ProviderCollectionKind::SavedAlbums,
            ProviderCollectionKind::FollowedArtists,
            ProviderCollectionKind::Playlists,
        ]
        .map(|kind| host.library_items(kind).unwrap_or_default());
        Self { revision, rows }
    }

    pub(crate) fn inputs<'a>(&'a self, base: UnifiedInputs<'a>) -> UnifiedInputs<'a> {
        let [tracks, albums, artists, playlists] = &self.rows;
        UnifiedInputs {
            remote_tracks: tracks,
            remote_albums: albums,
            remote_artists: artists,
            remote_playlists: playlists,
            ..base
        }
    }
}

/// The local half of the merge as it was when the reload started.
struct LocalRows {
    tracks: Arc<[Track]>,
    recent: Arc<[u32]>,
    albums: Arc<[Album]>,
    artists: Arc<[Artist]>,
    playlists: Vec<PlaylistSummary>,
}

impl TimbreApp {
    /// Rebuild the merged lists once the host has stored new provider rows.
    pub(crate) fn reload_unified_if_changed(&mut self, cx: &mut Context<Self>) {
        let revision = self.host.library_revision();
        let catalog = &mut self.state.catalog;
        if catalog.library_revision.is_none_or(|seen| seen == revision) {
            return;
        }
        catalog.library_revision = Some(revision);
        let [recent, ..] = &catalog.track_orders;
        let local = LocalRows {
            tracks: Arc::clone(&catalog.tracks),
            recent: Arc::clone(recent),
            albums: Arc::clone(&catalog.albums),
            artists: Arc::clone(&catalog.artists),
            playlists: catalog.playlists.clone(),
        };
        let (album_filter, track_sort) = (catalog.album_filter, catalog.track_sort);
        let source_filter = catalog.unified.source_filter.clone();
        self.spawn_scoped(
            move |host| {
                let unified =
                    UnifiedLibrary::build(RemoteRows::load(host.as_ref()).inputs(UnifiedInputs {
                        local_tracks: &local.tracks,
                        local_recent: &local.recent,
                        local_albums: &local.albums,
                        local_artists: &local.artists,
                        local_playlists: &local.playlists,
                        album_filter,
                        track_sort,
                        source_filter,
                        ..UnifiedInputs::default()
                    }));
                (unified, local)
            },
            move |app, (unified, local), cx| {
                let catalog = &mut app.state.catalog;
                if catalog.library_revision != Some(revision) {
                    return;
                }
                let same_local = Arc::ptr_eq(&catalog.tracks, &local.tracks)
                    && Arc::ptr_eq(&catalog.albums, &local.albums)
                    && Arc::ptr_eq(&catalog.artists, &local.artists)
                    && catalog.playlists == local.playlists;
                if same_local {
                    catalog.replace_unified(unified);
                    cx.notify();
                } else {
                    // A refresh landed meanwhile; merge again with its rows.
                    catalog.library_revision = Some(revision.wrapping_sub(1));
                }
            },
            cx,
        );
    }

    /// Without local music the first screen after connecting is Home. Called
    /// when the library and when the provider list arrive, in either order.
    pub(crate) fn open_home_when_online_only(&mut self, cx: &mut Context<Self>) {
        if self.state.catalog.library_revision.is_none()
            || self.state.connection.offline_mode
            || self.state.home.unsupported
            || !self.state.sources.has_providers()
            || self.state.catalog.unified.has_local_rows
            || self.state.route != (Route::Albums { detail: None })
            || !self.state.nav_back.is_empty()
        {
            return;
        }
        let _ = self.state.apply_route(Route::Home);
        self.sync_sidebar_rail(Instant::now(), cx);
        self.ensure_home_loaded(cx);
    }

    /// Play the Tracks list as it is shown, starting at `display_idx`.
    pub(crate) fn play_tracks_window(&mut self, display_idx: usize, cx: &mut Context<Self>) {
        let (rows, start) = self.state.catalog.unified.tracks_around(display_idx);
        let Some(start_id) = rows.get(start).map(|r| r.id().to_owned()) else {
            return;
        };
        let remote: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                CatalogRow::Remote(item) => Some(item.as_ref().clone()),
                CatalogRow::Local(_) => None,
            })
            .collect();
        let mut adopted: HashMap<String, Track> = self
            .adopt_remote_tracks(&remote, cx)
            .into_iter()
            .map(|t| (t.id.as_str().to_owned(), t))
            .collect();
        let tracks: Vec<Track> = rows
            .into_iter()
            .filter_map(|r| match r {
                CatalogRow::Local(track) => Some(track),
                CatalogRow::Remote(item) => adopted.remove(&item.id),
            })
            .collect();
        if let Some(start) = tracks.iter().position(|t| t.id.as_str() == start_id) {
            self.action_play_tracks(tracks, start, false, cx);
        }
    }
}
