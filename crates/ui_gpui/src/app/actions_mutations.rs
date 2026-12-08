//! Playlist edits, favorites with rollback, offline downloads, artwork cache
//! fetches, audio output device switching, and UI preference persistence.

use crate::app::TimbreApp;
use crate::app::art_cache::{
    ArtFetchOutcome, ArtSize, HERO_ART_SIZE_PX, MINI_ART_SIZE_PX, THUMB_ART_SIZE_PX,
    decode_square_cover_image,
};
use crate::host::UiPrefs;
use gpui::{Context, RenderImage};
use std::sync::Arc;
use timbre_client_kernel::{
    AlbumId, ArtId, Fallible, FavoriteKind, PlaylistId, ReplayGainMode, Track, TrackId,
};

impl TimbreApp {
    pub(crate) fn action_create_playlist(&mut self, cx: &mut Context<Self>) {
        let name = self.new_playlist_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.spawn_scoped(
            move |host| host.create_playlist(&name, Vec::new()),
            |app, res, cx| match res {
                Ok(summary) => {
                    app.new_playlist_input
                        .update(cx, |input, cx| input.set_value("", cx));
                    let pid = summary.id.clone();
                    if !app.state.catalog.playlists.iter().any(|p| p.id == pid) {
                        app.state.catalog.playlists.push(summary);
                    }
                    app.action_select_playlist(pid, cx);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    pub(crate) fn action_delete_playlist(
        &mut self,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) {
        if !self
            .state
            .connection
            .deleting_playlists
            .insert(playlist_id.clone())
        {
            return;
        }
        let pid = playlist_id.clone();
        self.spawn_scoped(
            move |host| host.delete_playlist(&pid),
            move |app, res, cx| {
                app.state.connection.deleting_playlists.remove(&playlist_id);
                match res {
                    Ok(()) => {
                        app.state.catalog.playlists.retain(|p| p.id != playlist_id);
                        app.state.selected_playlist.clear_if(&playlist_id);
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn action_toggle_track_favorite(&mut self, id: &TrackId, cx: &mut Context<Self>) {
        let next_starred = !self.state.catalog.is_track_favorite(id);
        set_track_fav(&mut self.state.catalog.favorite_track_ids, id, next_starred);
        cx.notify();
        let rollback_id = id.clone();
        self.commit_favorite_mutation(
            FavoriteKind::Track,
            id.as_str().to_owned(),
            next_starred,
            move |app| {
                set_track_fav(
                    &mut app.state.catalog.favorite_track_ids,
                    &rollback_id,
                    !next_starred,
                );
            },
            cx,
        );
    }

    pub(crate) fn action_toggle_album_favorite(&mut self, id: &AlbumId, cx: &mut Context<Self>) {
        let next_starred = !self.state.catalog.is_album_favorite(id);
        set_album_fav(&mut self.state.catalog.favorite_album_ids, id, next_starred);
        cx.notify();
        let rollback_id = id.clone();
        self.commit_favorite_mutation(
            FavoriteKind::Album,
            id.as_str().to_owned(),
            next_starred,
            move |app| {
                set_album_fav(
                    &mut app.state.catalog.favorite_album_ids,
                    &rollback_id,
                    !next_starred,
                );
            },
            cx,
        );
    }

    fn commit_favorite_mutation(
        &self,
        kind: FavoriteKind,
        entity_id: String,
        next_starred: bool,
        rollback: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.spawn_scoped(
            move |host| {
                host.toggle_favorite(kind, &entity_id, next_starred)?;
                host.list_favorites()
            },
            move |app, res, cx| match res {
                Ok(favs) => {
                    app.state.catalog.favorite_albums = Arc::from(favs.albums);
                    app.state.catalog.favorite_tracks = Arc::from(favs.tracks);
                    app.state.catalog.set_favorite_ids(favs.favorite_ids);
                    cx.notify();
                }
                Err(err) => {
                    rollback(app);
                    app.route_failure(&err, cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn action_download_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        if !self
            .state
            .connection
            .active_downloads
            .insert(album_id.clone())
        {
            return;
        }
        self.state.connection.busy_downloading = true;
        self.sync_leaf_views(cx);
        cx.notify();
        let req_id = album_id.clone();
        self.spawn_scoped(
            move |host| -> Fallible<(usize, Vec<TrackId>)> {
                let count = host.download_album_offline(&req_id)?;
                let ids = host.offline_track_ids().unwrap_or_default();
                Ok((count, ids))
            },
            move |app, res, cx| {
                app.state.connection.active_downloads.remove(&album_id);
                app.state.connection.busy_downloading =
                    !app.state.connection.active_downloads.is_empty();
                match res {
                    Ok((_, ids)) => {
                        app.state.catalog.offline_track_ids = ids.into_iter().collect();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_switch_output_device(
        &mut self,
        device_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.state.playback.device_switch_seq =
            self.state.playback.device_switch_seq.wrapping_add(1);
        let req_seq = self.state.playback.device_switch_seq;
        let host = Arc::clone(&self.host);
        let requested = device_id.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.switch_output_device(requested.as_deref()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.playback.device_switch_seq != req_seq {
                    return;
                }
                match res {
                    Ok(info) => {
                        app.state.playback.selected_output_device_id = if device_id.is_some() {
                            Some(info.id)
                        } else {
                            None
                        };
                        app.persist_ui_prefs();
                        cx.notify();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            });
        })
        .detach();
    }

    pub(crate) fn action_set_replay_gain(&mut self, mode: ReplayGainMode, cx: &mut Context<Self>) {
        self.playback.set_replay_gain(mode);
        let _ = self.host.set_replay_gain(mode);
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Look up cover art in the tri-pool GPU cache using `&self`, spawning a
    /// bounded epoch-guarded fetch whenever the exact requested tier misses.
    pub(crate) fn cover_image(
        &self,
        art_id: Option<&ArtId>,
        size: ArtSize,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let art_id = art_id?;
        let (existing, exact_hit) = self
            .art_cache
            .update(cx, |cache, _| cache.get_or_fallback(art_id, size));
        if exact_hit {
            return existing;
        }
        let fetch_epoch = self
            .art_cache
            .update(cx, |cache, _| cache.begin_fetch(art_id, size));
        if let Some(epoch) = fetch_epoch {
            self.spawn_art_fetch(epoch, art_id.clone(), size, cx);
        }
        existing
    }

    fn spawn_art_fetch(&self, epoch: u64, art_owned: ArtId, size: ArtSize, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let offline = self.state.connection.offline_mode;
        let size_px = match size {
            ArtSize::Mini => MINI_ART_SIZE_PX,
            ArtSize::Thumb => THUMB_ART_SIZE_PX,
            ArtSize::Hero => HERO_ART_SIZE_PX,
        };
        let cache_entity = self.art_cache.clone();
        cx.spawn(async move |this, cx| {
            let (id, outcome) = cx
                .background_executor()
                .spawn(async move {
                    let outcome = match host.fetch_artwork(&art_owned, size_px) {
                        Ok(Some(asset)) => ArtFetchOutcome::Loaded {
                            image: decode_square_cover_image(&asset.bytes, size_px),
                            palette: asset.palette,
                        },
                        // Offline misses must never poison the negative cache once back online.
                        Ok(None) if offline => ArtFetchOutcome::TransientError,
                        Ok(None) => ArtFetchOutcome::NotFound,
                        Err(_) => ArtFetchOutcome::TransientError,
                    };
                    (art_owned, outcome)
                })
                .await;
            let next = cache_entity
                .update(cx, |cache, cx| {
                    cache.finish_fetch(epoch, id, size, outcome, cx)
                })
                .ok()
                .flatten();
            if let Some((next_epoch, next_id, next_size)) = next {
                let _ = this.update(cx, |app, cx| {
                    app.spawn_art_fetch(next_epoch, next_id, next_size, cx);
                });
            }
        })
        .detach();
    }

    fn collect_ui_prefs(&self) -> UiPrefs {
        let pos_ms = if self.state.playback.loading_track_key.is_some() {
            self.state.playback.elapsed_secs.saturating_mul(1_000)
        } else {
            self.effective_seek_base_ms()
        };
        let server_id = self
            .state
            .connection
            .connected_server
            .as_ref()
            .map(|s| s.server_id.clone());
        let mut session = self.playback.snapshot_session(
            server_id.clone(),
            pos_ms,
            self.state.theme,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.state.right_tab,
            self.state.playback.selected_output_device_id.clone(),
        );
        session.reduce_motion = self.state.reduce_motion;
        UiPrefs {
            servers: self.state.connection.saved_servers.clone(),
            last_server_id: server_id,
            session,
        }
    }

    pub(crate) fn persist_ui_prefs(&self) {
        self.host.save_ui_prefs(&self.collect_ui_prefs());
    }

    pub(crate) fn persist_ui_prefs_sync(&self) {
        self.host.save_ui_prefs_sync(&self.collect_ui_prefs());
    }

    pub(crate) fn resolve_track_local(&self, id: &TrackId) -> Option<Track> {
        if let Some(track) = self.state.catalog.queue_tracks.iter().find(|t| &t.id == id) {
            return Some(track.clone());
        }
        if let Some(track) = self.state.catalog.track_by_id(id) {
            return Some(track.clone());
        }
        self.state
            .catalog
            .favorite_tracks
            .iter()
            .chain(
                self.state
                    .selected_album
                    .value()
                    .into_iter()
                    .flat_map(|a| a.tracks.items.iter()),
            )
            .chain(
                self.state
                    .selected_playlist
                    .value()
                    .into_iter()
                    .flat_map(|(_, trs)| trs.iter()),
            )
            .find(|t| &t.id == id)
            .cloned()
    }
}

fn set_track_fav(set: &mut std::collections::HashSet<TrackId>, id: &TrackId, starred: bool) {
    if starred {
        set.insert(id.clone());
    } else {
        set.remove(id);
    }
}

fn set_album_fav(set: &mut std::collections::HashSet<AlbumId>, id: &AlbumId, starred: bool) {
    if starred {
        set.insert(id.clone());
    } else {
        set.remove(id);
    }
}
