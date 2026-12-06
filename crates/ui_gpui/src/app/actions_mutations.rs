//! Playlist edits, favorites, offline downloads, artwork cache fetches,
//! audio output device switching, and UI preference persistence.

use crate::app::TimbreApp;
use crate::app::art_cache::{
    ArtSize, HERO_ART_SIZE_PX, MINI_ART_SIZE_PX, THUMB_ART_SIZE_PX, decode_square_cover_image,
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
        self.new_playlist_input
            .update(cx, |input, cx| input.set_value("", cx));
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.create_playlist(&name, Vec::new()) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(summary) => {
                    let pid = summary.id.clone();
                    app.state.playlists.push(summary);
                    app.action_select_playlist(pid, cx);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_delete_playlist(
        &mut self,
        playlist_id: PlaylistId,
        cx: &mut Context<Self>,
    ) {
        let host = Arc::clone(&self.host);
        let pid = playlist_id.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.delete_playlist(&pid) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.state.playlists.retain(|p| p.id != playlist_id);
                    if app.state.selected_playlist_id.as_ref() == Some(&playlist_id) {
                        app.state.selected_playlist = None;
                        app.state.selected_playlist_id = None;
                    }
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_toggle_favorite(
        &mut self,
        kind: FavoriteKind,
        entity_id: String,
        cx: &mut Context<Self>,
    ) {
        let key = (kind, entity_id.clone());
        let next_starred = !self.state.favorite_set.contains(&key);
        if next_starred {
            self.state.favorite_set.insert(key);
        } else {
            self.state.favorite_set.remove(&key);
        }
        cx.notify();

        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    host.toggle_favorite(kind, &entity_id, next_starred)?;
                    host.list_favorites()
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(favs) => {
                    app.state.favorite_albums = favs.albums;
                    app.state.favorite_tracks = favs.tracks;
                    app.state.favorite_set = favs.favorite_ids.into_iter().collect();
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_download_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        self.state.busy_downloading = true;
        self.sync_leaf_views(cx);
        cx.notify();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res: Fallible<(usize, Vec<TrackId>)> = cx
                .background_executor()
                .spawn(async move {
                    let count = host.download_album_offline(&album_id)?;
                    let ids = host.offline_track_ids().unwrap_or_default();
                    Ok((count, ids))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy_downloading = false;
                match res {
                    Ok((_, ids)) => {
                        app.state.offline_track_ids = ids.into_iter().collect();
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_switch_output_device(
        &mut self,
        device_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let host = Arc::clone(&self.host);
        let requested = device_id.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.switch_output_device(requested.as_deref()) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(info) => {
                    app.state.selected_output_device_id = if device_id.is_some() {
                        Some(info.id)
                    } else {
                        None
                    };
                    app.persist_ui_prefs();
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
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

    /// Look up cover art in the tri-pool GPU cache, spawning a bounded async fetch
    /// whenever the exact requested tier (`Mini`, `Thumb`, or `Hero`) misses.
    pub(crate) fn cover_image(
        &mut self,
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
        let should_fetch = self
            .art_cache
            .update(cx, |cache, _| cache.begin_fetch(art_id, size));
        if should_fetch {
            let host = Arc::clone(&self.host);
            let art_owned = art_id.clone();
            let size_px = match size {
                ArtSize::Mini => MINI_ART_SIZE_PX,
                ArtSize::Thumb => THUMB_ART_SIZE_PX,
                ArtSize::Hero => HERO_ART_SIZE_PX,
            };
            let cache_entity = self.art_cache.clone();
            cx.spawn(async move |_, cx| {
                let decoded = cx
                    .background_executor()
                    .spawn(async move {
                        match host.fetch_artwork(&art_owned, size_px) {
                            Ok(Some(asset)) => {
                                let img = decode_square_cover_image(&asset.bytes, size_px);
                                (art_owned, img, asset.palette)
                            }
                            _ => (art_owned, None, None),
                        }
                    })
                    .await;
                let (id, img, pal) = decoded;
                let _ = cache_entity.update(cx, |cache, cx| {
                    cache.finish_fetch(id, size, img, pal, cx);
                });
            })
            .detach();
        }
        existing
    }

    pub(crate) fn persist_ui_prefs(&self) {
        let pos_ms = self
            .state
            .pending_resume_ms
            .unwrap_or_else(|| self.host.clock().position_ms());
        let server_id = self
            .state
            .connected_server
            .as_ref()
            .map(|s| s.server_id.clone());
        let session = self.playback.snapshot_session(
            server_id.clone(),
            pos_ms,
            self.state.theme,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.state.right_tab,
            self.state.selected_output_device_id.clone(),
        );
        self.host.save_ui_prefs(&UiPrefs {
            servers: self.state.saved_servers.clone(),
            last_server_id: server_id,
            session,
        });
    }

    pub(crate) fn is_favorite(&self, kind: FavoriteKind, id: &str) -> bool {
        self.state.favorite_set.contains(&(kind, id.to_owned()))
    }

    pub(crate) fn resolve_track_local(&self, id: &TrackId) -> Option<Track> {
        self.state
            .queue_tracks
            .iter()
            .chain(self.state.tracks.iter())
            .chain(self.state.favorite_tracks.iter())
            .chain(
                self.state
                    .selected_album
                    .iter()
                    .flat_map(|a| a.tracks.items.iter()),
            )
            .chain(
                self.state
                    .selected_playlist
                    .iter()
                    .flat_map(|(_, trs)| trs.iter()),
            )
            .find(|t| &t.id == id)
            .cloned()
    }
}
