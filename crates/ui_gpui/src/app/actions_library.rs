//! Library refresh, scan status polling, sorting, and stale-safe detail
//! hydration actions.

use crate::app::TimbreApp;
use crate::app::actions_library_sort::{RefreshRequest, RefreshSnapshot, load_refresh_snapshot};
use crate::app::state::{AlbumFilter, Route, TrackSort, compute_filtered_album_indices};
use gpui::{Context, ScrollStrategy};
use std::collections::HashSet;
use std::time::Instant;
use timbre_client_core::{RecoveryAction, RecoveryRouter, ToastRecovery};
use timbre_client_kernel::{
    AlbumId, AlbumSort, ArtistId, FolderEntry, FolderId, PlaylistId, RecoveryKind, SphereMode,
    TrackId,
};

impl TimbreApp {
    pub(crate) fn action_refresh_library(&mut self, cx: &mut Context<Self>) {
        let req_album_sort = self.state.catalog.album_sort;
        let req_album_filter = self.state.catalog.album_filter;
        let expected_album = self.state.selected_album.id().cloned();
        let expected_artist = self.state.selected_artist.id().cloned();
        let expected_playlist = self.state.selected_playlist.id().cloned();
        let req = RefreshRequest {
            album_sort: req_album_sort,
            album_filter: req_album_filter,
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
        };

        self.spawn_scoped(
            move |host| load_refresh_snapshot(host.as_ref(), req),
            move |app, snap, cx| {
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
    }

    #[expect(
        clippy::too_many_arguments,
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
        }
        if let Some(detail) = snap.first_artist {
            let id = detail.0.artist.id.clone();
            self.state
                .selected_artist
                .resolve_refresh(expected_artist, id, detail);
        }
        if let Some(detail) = snap.first_playlist {
            let id = detail.0.summary.id.clone();
            self.state
                .selected_playlist
                .resolve_refresh(expected_playlist, id, detail);
        }
        self.restore_active_track_from_queue(cx);
        if self.state.current_folder.id().is_none()
            && let Some(root) = self.state.catalog.folder_roots.first()
        {
            let fid = root.folder_id.clone();
            self.action_open_folder(fid, false, cx);
        }
        cx.notify();
    }

    pub(crate) fn action_set_track_sort(&mut self, sort: TrackSort, cx: &mut Context<Self>) {
        if self.state.catalog.track_sort == sort {
            return;
        }
        self.state.catalog.track_sort = sort;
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
            self.playback.set_active_track(track, key, resume_ms);
            self.host.set_stopped_clock(dur_ms, resume_ms);
            self.state.playback.elapsed_secs = resume_ms / 1_000;
            self.sync_clock_labels(self.state.playback.elapsed_secs, dur_ms, cx);
            self.scrubber.update(cx, |_, cx| cx.notify());
            self.sync_leaf_views(cx);
        }
    }

    pub(crate) fn action_poll_scan_status(&mut self, cx: &mut Context<Self>) {
        self.spawn_scoped(
            move |host| host.scan_status(),
            move |app, res, cx| {
                if let Ok(status) = res {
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
                        app.action_sync_now(cx);
                    }
                    if state_changed {
                        app.sync_leaf_views(cx);
                        cx.notify();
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
        self.album_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
        self.spawn_scoped(
            move |host| host.list_albums(sort),
            move |app, res, cx| {
                if app.state.catalog.album_sort != sort {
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

    pub(crate) fn action_select_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        self.state.selected_album.request(album_id.clone());
        let expected_id = album_id.clone();
        self.spawn_scoped(
            move |host| host.album_detail(&album_id),
            move |app, res, cx| {
                if !app.state.selected_album.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        if app.state.selected_album.resolve(&expected_id, detail)
                            && app.state.route.is_album_detail()
                        {
                            app.state.motion.begin_detail(Instant::now());
                        }
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn action_select_artist(&mut self, artist_id: ArtistId, cx: &mut Context<Self>) {
        self.state.selected_artist.request(artist_id.clone());
        cx.notify();
        let expected_id = artist_id.clone();
        self.spawn_scoped(
            move |host| host.artist_detail(&artist_id),
            move |app, res, cx| {
                if !app.state.selected_artist.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        if app.state.selected_artist.resolve(&expected_id, detail)
                            && app.state.route == Route::Artists
                        {
                            app.state.motion.begin_detail(Instant::now());
                        }
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn action_open_folder(
        &mut self,
        folder_id: FolderId,
        push_history: bool,
        cx: &mut Context<Self>,
    ) {
        if push_history && let Some(cur) = self.state.current_folder.value() {
            self.state.folder_history.push(cur.id.clone());
        }
        self.state.current_folder.request(folder_id.clone());
        cx.notify();
        let expected_id = folder_id.clone();
        self.spawn_scoped(
            move |host| host.folder_detail(&folder_id),
            move |app, res, cx| {
                if !app.state.current_folder.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(mut folder) => {
                        folder.children.items.retain(|e| {
                            matches!(e, FolderEntry::Folder { .. } | FolderEntry::Audio { .. })
                        });
                        app.state.current_folder.resolve(&expected_id, folder);
                        app.folders_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn action_select_playlist(
        &mut self,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) {
        self.state.selected_playlist.request(playlist_id.clone());
        cx.notify();
        let expected_id = playlist_id.clone();
        self.spawn_scoped(
            move |host| host.playlist_detail(&playlist_id),
            move |app, res, cx| {
                if !app.state.selected_playlist.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        if app.state.selected_playlist.resolve(&expected_id, detail)
                            && app.state.route == Route::Playlists
                        {
                            app.state.motion.begin_detail(Instant::now());
                        }
                        app.playlist_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                    Err(err)
                        if app.state.connection.offline_mode
                            && err.recovery == RecoveryKind::Offline =>
                    {
                        app.state.show_toast(
                            ToastRecovery {
                                sphere_mode: SphereMode::Offline,
                                title: "Playlist not cached offline".to_owned(),
                                detail: "Connect to the server to load this playlist's tracks."
                                    .to_owned(),
                                actions: vec![RecoveryAction::Dismiss],
                            },
                            Instant::now(),
                        );
                        app.sync_leaf_views(cx);
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }
}
