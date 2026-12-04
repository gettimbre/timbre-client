//! Library refresh, scan status polling, sorting, and detail hydration actions.

use crate::app::TimbreApp;
use gpui::Context;
use std::collections::HashSet;
use std::sync::Arc;
use timbre_client_core::{RecoveryAction, RecoveryRouter, SearchIndex, ToastRecovery};
use timbre_client_kernel::{
    AlbumId, AlbumSort, ArtistId, FolderId, PlaylistId, RecoveryKind, SphereMode,
};

impl TimbreApp {
    pub(crate) fn action_refresh_library(&mut self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let sort = self.state.album_sort;
        let selected_album = self.state.selected_album_id.clone();
        let selected_artist = self.state.selected_artist_id.clone();
        let selected_playlist = self.state.selected_playlist_id.clone();
        let queue_ids = self.playback.queue().visible_tracks();

        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let albums = host.list_albums(sort).unwrap_or_default();
                    let artists = host.list_artists().unwrap_or_default();
                    let tracks = host.list_tracks(5_000, 0).unwrap_or_default();
                    let favorites = host.list_favorites().unwrap_or_default();
                    let playlists = host.list_playlists().unwrap_or_default();
                    let search_entries = host.load_search_entries().unwrap_or_default();
                    let offline_ids = host.offline_track_ids().unwrap_or_default();
                    let folders = host.list_folders().unwrap_or_default();

                    let first_album = selected_album
                        .or_else(|| albums.first().map(|a| a.id.clone()))
                        .and_then(|id| host.album_detail(&id).ok());
                    let first_artist = selected_artist
                        .or_else(|| artists.first().map(|a| a.id.clone()))
                        .and_then(|id| host.artist_detail(&id).ok());
                    let first_playlist = selected_playlist
                        .or_else(|| playlists.first().map(|p| p.id.clone()))
                        .and_then(|id| host.playlist_detail(&id).ok());
                    let mut hydrated_queue = Vec::with_capacity(queue_ids.len());
                    for tid in &queue_ids {
                        if let Ok(Some(tr)) = host.track_by_id(tid) {
                            hydrated_queue.push(tr);
                        }
                    }

                    (
                        albums,
                        artists,
                        tracks,
                        favorites,
                        playlists,
                        search_entries,
                        offline_ids,
                        folders,
                        first_album,
                        first_artist,
                        first_playlist,
                        hydrated_queue,
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                let (
                    albums,
                    artists,
                    tracks,
                    favorites,
                    playlists,
                    search_entries,
                    offline_ids,
                    folders,
                    first_album,
                    first_artist,
                    first_playlist,
                    hydrated_queue,
                ) = loaded;
                app.state.albums = albums;
                app.state.artists = artists;
                app.state.tracks = tracks;
                app.state.favorite_albums = favorites.albums;
                app.state.favorite_tracks = favorites.tracks;
                app.state.favorite_set = favorites.favorite_ids.into_iter().collect();
                app.state.playlists = playlists;
                app.state.search_index = SearchIndex::new(search_entries);
                app.state.offline_track_ids = offline_ids.into_iter().collect::<HashSet<_>>();
                app.state.folder_roots = folders;
                app.state.selected_album_id = first_album.as_ref().map(|d| d.album.id.clone());
                app.state.selected_album = first_album;
                app.state.selected_artist_id =
                    first_artist.as_ref().map(|(d, _)| d.artist.id.clone());
                app.state.selected_artist = first_artist;
                app.state.selected_playlist_id =
                    first_playlist.as_ref().map(|(p, _)| p.summary.id.clone());
                app.state.selected_playlist = first_playlist;
                app.state.queue_tracks = hydrated_queue;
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
            self.expand_scrubber.update(cx, |_, cx| cx.notify());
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
