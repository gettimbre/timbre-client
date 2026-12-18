//! Library refresh, scan status polling, sorting, and stale-safe detail
//! hydration actions.

use crate::app::TimbreApp;
use crate::app::actions_library_sort::{RefreshRequest, RefreshSnapshot, load_refresh_snapshot};
use crate::app::art_cache::ArtSize;
use crate::app::state::{AlbumFilter, TrackSort, compute_filtered_album_indices};
use gpui::{Context, ScrollStrategy};
use std::collections::HashSet;
use timbre_client_core::RecoveryRouter;
use timbre_client_kernel::{AlbumId, AlbumSort, ArtistId, PlaylistId, RecoveryKind, TrackId};

impl TimbreApp {
    pub(crate) fn action_refresh_library(&mut self, cx: &mut Context<Self>) {
        self.action_refresh_library_catalog(true, cx);
    }

    pub(crate) fn action_refresh_library_catalog(
        &mut self,
        refresh_providers: bool,
        cx: &mut Context<Self>,
    ) {
        self.state.connection.refresh_seq = self.state.connection.refresh_seq.wrapping_add(1);
        let req_seq = self.state.connection.refresh_seq;
        let req_album_sort = self.state.catalog.album_sort;
        let req_album_filter = self.state.catalog.album_filter;
        let req_track_sort = self.state.catalog.track_sort;
        let req_source_filter = self.state.catalog.unified.source_filter.clone();
        let expected_album = self.state.selected_album.id().cloned();
        let expected_artist = self.state.selected_artist.id().cloned();
        let expected_playlist = self.state.selected_playlist.id().cloned();
        let req = RefreshRequest {
            album_sort: req_album_sort,
            album_filter: req_album_filter,
            track_sort: req_track_sort,
            source_filter: req_source_filter,
            selected_album: expected_album.clone(),
            selected_artist: expected_artist.clone(),
            selected_playlist: expected_playlist.clone(),
            active_artist_id: self
                .playback
                .active_track()
                .and_then(|t| t.credits.first())
                .map(|c| c.artist_id.clone()),
            cur_queue_id: self.playback.queue().current_track().cloned(),
            queue_ids: self.playback.queue().visible_tracks(),
            fallback_albums: self.state.catalog.albums.clone(),
        };

        self.spawn_scoped(
            move |host| load_refresh_snapshot(host.as_ref(), req),
            move |app, snap, cx| {
                if app.state.connection.refresh_seq != req_seq {
                    return;
                }
                app.apply_refresh_snapshot(
                    snap,
                    req_album_sort,
                    req_album_filter,
                    expected_album.as_ref(),
                    expected_artist.as_ref(),
                    expected_playlist.as_ref(),
                    cx,
                );
            },
            cx,
        );

        // Fetch network folder roots separately so a slow/hanging server never
        // delays the instant local SQLite catalog refresh.
        if !self.state.connection.offline_mode {
            if refresh_providers {
                self.action_refresh_providers(cx);
            }
            self.spawn_scoped(
                move |host| host.list_folders().ok(),
                |app, folders_opt, cx| {
                    if app.state.connection.offline_mode {
                        return;
                    }
                    if let Some(folders) = folders_opt {
                        app.state.catalog.folder_roots = folders;
                        if app.state.current_folder.id().is_none()
                            && let Some(root) = app.state.catalog.folder_roots.first()
                        {
                            let fid = root.folder_id.clone();
                            let name = root.name.clone();
                            app.action_open_folder(fid, Some(name), false, cx);
                        }
                        cx.notify();
                    }
                },
                cx,
            );
        }
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "applies per-section refresh snapshot while preserving stale-selection expectations"
    )]
    fn apply_refresh_snapshot(
        &mut self,
        snap: RefreshSnapshot,
        req_album_sort: AlbumSort,
        req_album_filter: AlbumFilter,
        expected_album: Option<&AlbumId>,
        expected_artist: Option<&ArtistId>,
        expected_playlist: Option<&PlaylistId>,
        cx: &mut Context<Self>,
    ) {
        if let Some(alb) = snap.albums
            && self.state.catalog.album_sort == req_album_sort
        {
            let filtered = if self.state.catalog.album_filter == req_album_filter {
                alb.filtered_album_indices
            } else {
                compute_filtered_album_indices(&alb.albums, self.state.catalog.album_filter)
            };
            self.state.catalog.albums = alb.albums;
            self.state.catalog.folded_albums = alb.folded_albums;
            self.state.catalog.genres = alb.genres;
            self.state.catalog.filtered_album_indices = filtered;
        }
        if let Some(artists) = snap.artists {
            self.state.catalog.artists = artists;
        }
        if let Some(trs) = snap.tracks {
            self.state.catalog.tracks = trs.tracks;
            self.state.catalog.track_orders = trs.track_orders;
            self.state.catalog.track_index = trs.track_index;
        }
        if let Some(favs) = snap.favorites {
            self.state.catalog.favorite_albums = favs.albums;
            self.state.catalog.favorite_tracks = favs.tracks;
            self.state.catalog.set_favorite_ids(favs.ids);
        }
        if let Some(recent) = snap.recent_albums {
            self.state.catalog.recent_albums = recent;
        }
        if let Some(playlists) = snap.playlists {
            self.state.catalog.playlists = playlists;
        }
        if let Some(index) = snap.search_index {
            self.state.catalog.search_index = index;
        }
        if let Some(offline_ids) = snap.offline_ids {
            self.state.catalog.offline_track_ids = offline_ids;
        }
        if let Some(folders) = snap.folders {
            self.state.catalog.folder_roots = folders;
        }
        if let Some(entities) = snap.federated_entities {
            self.state.sources.set_entities(entities);
        }
        let cur_source_filter = self.state.catalog.unified.source_filter.clone();
        self.state.catalog.unified = snap.unified;
        if self.state.catalog.unified.source_filter == cur_source_filter {
            self.state.catalog.unified.recompute_filters(
                self.state.catalog.album_filter,
                self.state.catalog.track_sort,
            );
        } else {
            self.state.catalog.unified.set_source_filter(
                cur_source_filter,
                self.state.catalog.album_filter,
                self.state.catalog.track_sort,
            );
        }

        // Merge hydrated queue metadata so tracks added while refresh was in
        // flight keep their metadata instead of being dropped.
        let mut seen: HashSet<TrackId> = self
            .state
            .catalog
            .queue_tracks
            .iter()
            .map(|t| t.id.clone())
            .collect();
        for tr in snap.hydrated_queue {
            if seen.insert(tr.id.clone()) {
                self.state.catalog.queue_tracks.push(tr);
            }
        }
        self.state.catalog.bump_epoch();

        if let Some(detail) = snap.first_album {
            let id = detail.album.id.clone();
            self.state
                .selected_album
                .resolve_refresh(expected_album, id, detail);
        } else if let Some(exp) = expected_album
            && !self.state.catalog.albums.iter().any(|a| &a.id == exp)
        {
            self.state.selected_album.clear_if(exp);
        }
        if let Some(detail) = snap.first_artist {
            let id = detail.0.artist.id.clone();
            self.state
                .selected_artist
                .resolve_refresh(expected_artist, id.clone(), detail);
            if expected_artist.is_none()
                && let Some(idx) = self.state.catalog.artists.iter().position(|a| a.id == id)
            {
                self.artists_scroll
                    .scroll_to_item(idx, ScrollStrategy::Center);
            }
        } else if let Some(exp) = expected_artist
            && !self.state.catalog.artists.iter().any(|a| &a.id == exp)
        {
            self.state.selected_artist.clear_if(exp);
        }
        if let Some(detail) = snap.first_playlist {
            let id = detail.0.summary.id.clone();
            self.state
                .selected_playlist
                .resolve_refresh(expected_playlist, id, detail);
        } else if let Some(exp) = expected_playlist
            && !self.state.catalog.playlists.iter().any(|p| &p.id == exp)
        {
            self.state.selected_playlist.clear_if(exp);
        }
        self.restore_active_track_from_queue(cx);
        if !self.state.connection.offline_mode
            && !self.state.home.unsupported
            && self.state.sources.has_providers()
            && !self.state.catalog.unified.has_local_rows
            && self.state.route == (crate::app::state::Route::Albums { detail: None })
            && self.state.nav_back.is_empty()
        {
            let _ = self.state.apply_route(crate::app::state::Route::Home);
            self.sync_sidebar_rail(std::time::Instant::now(), cx);
            self.ensure_home_loaded(cx);
        }
        cx.notify();
    }

    pub(crate) fn action_set_track_sort(&mut self, sort: TrackSort, cx: &mut Context<Self>) {
        if self.state.catalog.track_sort == sort {
            return;
        }
        self.state.catalog.track_sort = sort;
        self.state
            .catalog
            .unified
            .recompute_filters(self.state.catalog.album_filter, sort);
        self.tracks_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn restore_active_track_from_queue(&mut self, cx: &mut Context<Self>) {
        if self.playback.active_track().is_none()
            && let Some(cur_id) = self.playback.queue().current_track().cloned()
            && let Some(track) = self.resolve_track_local(&cur_id)
        {
            let resume_ms = self.state.playback.pending_resume_ms.unwrap_or(0);
            let key = self.playback.allocate_track_key();
            let dur_ms = track.duration_ms;
            let track_id = track.id.clone();
            let art_id = track.cover_art_id.clone();
            self.playback.set_active_track(track, key, resume_ms);
            self.host.set_stopped_clock(dur_ms, resume_ms);
            self.state.playback.elapsed_secs = resume_ms / 1_000;
            let _ = self.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
            self.load_lyrics_for_track(track_id, key, cx);
            self.sync_clock_labels(self.state.playback.elapsed_secs, dur_ms, cx);
            self.scrubber.update(cx, |_, cx| cx.notify());
            self.sync_leaf_views(cx);
        }
    }

    pub(crate) fn action_poll_scan_status(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.scan_poll_in_flight || self.state.connection.offline_mode {
            return;
        }
        self.state.connection.scan_poll_in_flight = true;
        self.spawn_scoped(
            move |host| host.scan_status(),
            move |app, res, cx| {
                app.state.connection.scan_poll_in_flight = false;
                match res {
                    Ok(status) => {
                        app.state.connection.scan_poll_errors = 0;
                        let was_scanning = app.state.connection.busy_scanning;
                        let prev_unreadable = app
                            .state
                            .connection
                            .scan_status
                            .as_ref()
                            .map(|s| s.unreadable);
                        let next_banner = RecoveryRouter::scan_unreadable_banner(status.unreadable);
                        let banner_changed = app
                            .state
                            .recovery
                            .folder_banner
                            .as_ref()
                            .map(|b| b.message.as_str())
                            != next_banner.as_ref().map(|b| b.message.as_str());
                        let state_changed = status.scanning != was_scanning
                            || banner_changed
                            || prev_unreadable != Some(status.unreadable);

                        app.state.connection.busy_scanning = status.scanning;
                        app.state.recovery.folder_banner = next_banner;
                        app.state.connection.scan_status = Some(status);
                        if was_scanning && !app.state.connection.busy_scanning {
                            app.art_cache.update(cx, |cache, _| cache.clear_missing());
                            app.action_sync_now(cx);
                        }
                        if state_changed {
                            app.sync_leaf_views(cx);
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        app.state.connection.scan_poll_errors =
                            app.state.connection.scan_poll_errors.saturating_add(1);
                        if err.recovery == RecoveryKind::AuthRevoked
                            || app.state.connection.scan_poll_errors >= 3
                        {
                            app.state.connection.busy_scanning = false;
                            if err.recovery == RecoveryKind::AuthRevoked {
                                app.route_failure(&err, cx);
                            } else {
                                app.sync_leaf_views(cx);
                                cx.notify();
                            }
                        }
                    }
                }
            },
            cx,
        );
    }

    pub(crate) fn action_set_album_sort(&mut self, sort: AlbumSort, cx: &mut Context<Self>) {
        if self.state.catalog.album_sort == sort {
            return;
        }
        self.state.catalog.album_sort = sort;
        self.state.connection.album_sort_seq = self.state.connection.album_sort_seq.wrapping_add(1);
        let req_seq = self.state.connection.album_sort_seq;
        self.album_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
        self.spawn_scoped(
            move |host| host.list_albums(sort),
            move |app, res, cx| {
                if app.state.catalog.album_sort != sort
                    || app.state.connection.album_sort_seq != req_seq
                {
                    return;
                }
                match res {
                    Ok(albums) => {
                        app.state.catalog.set_albums(albums);
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }
}
