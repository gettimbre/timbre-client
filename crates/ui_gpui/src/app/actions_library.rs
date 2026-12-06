//! Library refresh, scan status polling, sorting, and detail hydration actions.

use crate::app::TimbreApp;
use crate::app::actions_library_sort::{
    RefreshRequest, load_refresh_snapshot, sort_catalog_tracks,
};
use crate::app::state::TrackSort;
use gpui::{Context, ScrollStrategy};
use std::collections::HashSet;
use std::sync::Arc;
use timbre_client_core::{RecoveryAction, RecoveryRouter, ToastRecovery};
use timbre_client_kernel::{
    AlbumId, AlbumSort, ArtistId, FolderId, PlaylistId, RecoveryKind, SphereMode,
};

impl TimbreApp {
    pub(crate) fn action_refresh_library(&mut self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let req_track_sort = self.state.track_sort;
        let req = RefreshRequest {
            album_sort: self.state.album_sort,
            track_sort: req_track_sort,
            selected_album: self.state.selected_album_id.clone(),
            selected_artist: self.state.selected_artist_id.clone(),
            selected_playlist: self.state.selected_playlist_id.clone(),
            active_artist_id: self
                .playback
                .active_track()
                .and_then(|t| t.credits.first())
                .map(|c| c.artist_id.clone()),
            cur_queue_id: self.playback.queue().current_track().cloned(),
            queue_ids: self.playback.queue().visible_tracks(),
        };

        cx.spawn(async move |this, cx| {
            let mut snap = cx
                .background_executor()
                .spawn(async move { load_refresh_snapshot(host.as_ref(), req) })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.state.track_sort != req_track_sort {
                    sort_catalog_tracks(&mut snap.tracks, app.state.track_sort, &snap.albums);
                }
                app.state.albums = snap.albums;
                app.state.artists = snap.artists;
                app.state.tracks = snap.tracks;
                app.state.favorite_albums = snap.favorites.albums;
                app.state.recent_albums = snap.recent_albums;
                app.state.favorite_tracks = snap.favorites.tracks;
                app.state.favorite_set = snap.favorites.favorite_ids.into_iter().collect();
                app.state.playlists = snap.playlists;
                app.state.search_index = snap.search_index;
                app.state.offline_track_ids = snap.offline_ids.into_iter().collect::<HashSet<_>>();
                app.state.folder_roots = snap.folders;
                app.state.selected_album_id = snap.first_album.as_ref().map(|d| d.album.id.clone());
                app.state.selected_album = snap.first_album;
                app.state.selected_artist_id =
                    snap.first_artist.as_ref().map(|(d, _)| d.artist.id.clone());
                app.state.selected_artist = snap.first_artist;
                app.state.selected_playlist_id = snap
                    .first_playlist
                    .as_ref()
                    .map(|(p, _)| p.summary.id.clone());
                app.state.selected_playlist = snap.first_playlist;
                app.state.queue_tracks = snap.hydrated_queue;
                app.restore_active_track_from_queue(cx);
                if app.state.current_folder.is_none()
                    && let Some(root) = app.state.folder_roots.first()
                {
                    let fid = root.folder_id.clone();
                    app.action_open_folder(fid, false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_set_track_sort(&mut self, sort: TrackSort, cx: &mut Context<Self>) {
        if self.state.track_sort == sort {
            return;
        }
        self.state.track_sort = sort;
        sort_catalog_tracks(&mut self.state.tracks, sort, &self.state.albums);
        self.tracks_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn restore_active_track_from_queue(&mut self, cx: &mut Context<Self>) {
        if self.playback.active_track().is_none()
            && let Some(cur_id) = self.playback.queue().current_track().cloned()
            && let Some(track) = self.resolve_track_local(&cur_id)
        {
            let resume_ms = self.state.pending_resume_ms.unwrap_or(0);
            let key = self.playback.allocate_track_key();
            let dur_ms = track.duration_ms;
            self.playback.set_active_track(track, key, resume_ms);
            self.host.set_stopped_clock(dur_ms, resume_ms);
            self.state.elapsed_secs = resume_ms / 1_000;
            self.sync_clock_labels(self.state.elapsed_secs, dur_ms, cx);
            self.scrubber.update(cx, |_, cx| cx.notify());
            self.sync_leaf_views(cx);
        }
    }

    pub(crate) fn action_poll_scan_status(&mut self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.scan_status() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(status) = res {
                    let was_scanning = app.state.busy_scanning;
                    app.state.busy_scanning = status.scanning;
                    app.state.folder_banner =
                        RecoveryRouter::scan_unreadable_banner(status.unreadable);
                    app.state.scan_status = Some(status);
                    if was_scanning && !app.state.busy_scanning {
                        app.action_sync_now(cx);
                    }
                    app.sync_leaf_views(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn action_set_album_sort(&mut self, sort: AlbumSort, cx: &mut Context<Self>) {
        if self.state.album_sort == sort {
            return;
        }
        self.state.album_sort = sort;
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.list_albums(sort) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(albums) => {
                    app.state.albums = albums;
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_select_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        self.state.selected_album_id = Some(album_id.clone());
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.album_detail(&album_id) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(detail) => {
                    app.state.selected_album = Some(detail);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_select_artist(&mut self, artist_id: ArtistId, cx: &mut Context<Self>) {
        self.state.selected_artist_id = Some(artist_id.clone());
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.artist_detail(&artist_id) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(detail) => {
                    app.state.selected_artist = Some(detail);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_open_folder(
        &mut self,
        folder_id: FolderId,
        push_history: bool,
        cx: &mut Context<Self>,
    ) {
        if push_history && let Some(cur) = &self.state.current_folder {
            self.state.folder_history.push(cur.id.clone());
        }
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.folder_detail(&folder_id) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(folder) => {
                    app.state.current_folder = Some(folder);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_select_playlist(
        &mut self,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) {
        self.state.selected_playlist_id = Some(playlist_id.clone());
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.playlist_detail(&playlist_id) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(detail) => {
                    app.state.selected_playlist = Some(detail);
                    cx.notify();
                }
                Err(err) if app.state.offline_mode && err.recovery == RecoveryKind::Offline => {
                    app.state.toast_recovery = Some(ToastRecovery {
                        sphere_mode: SphereMode::Offline,
                        title: "Playlist not cached offline".to_owned(),
                        detail: "Connect to the server to load this playlist's tracks.".to_owned(),
                        actions: vec![RecoveryAction::Dismiss],
                    });
                    app.sync_leaf_views(cx);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }
}
