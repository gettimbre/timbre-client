//! Stale-safe detail hydration actions for Album, Artist, Folder, and Playlist
//! selections with a 400 ms loading-hint wakeup timer.

use crate::app::TimbreApp;
use crate::app::motion::LOADING_HINT_DELAY;
use crate::scale::px;
use gpui::{Context, ScrollStrategy, point};
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::{
    AlbumId, ArtistId, FolderEntry, FolderId, PlaylistId, RecoveryKind, SphereMode,
};

impl TimbreApp {
    fn spawn_loading_hint_timer(
        &self,
        still_loading: impl Fn(&Self) -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.state.session_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_HINT_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch == epoch && still_loading(app) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn action_select_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        self.state.selected_album.request(album_id.clone());
        self.album_detail_scroll.set_offset(point(px(0.0), px(0.0)));
        let hint_id = album_id.clone();
        self.spawn_loading_hint_timer(
            move |app| {
                app.state.selected_album.is_current(&hint_id)
                    && app.state.selected_album.value().is_none()
            },
            cx,
        );
        let expected_id = album_id.clone();
        self.spawn_scoped(
            move |host| host.album_detail(&album_id),
            move |app, res, cx| {
                if !app.state.selected_album.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        app.state.selected_album.resolve(&expected_id, detail);
                        cx.notify();
                    }
                    Err(err) => {
                        app.state.selected_album.clear_if(&expected_id);
                        app.route_failure(&err, cx);
                    }
                }
            },
            cx,
        );
    }

    pub(crate) fn action_select_artist(&mut self, artist_id: ArtistId, cx: &mut Context<Self>) {
        self.state.selected_artist.request(artist_id.clone());
        self.artist_detail_scroll
            .set_offset(point(px(0.0), px(0.0)));
        if let Some(idx) = self
            .state
            .catalog
            .artists
            .iter()
            .position(|a| a.id == artist_id)
        {
            self.artists_scroll
                .scroll_to_item(idx, ScrollStrategy::Center);
        }
        cx.notify();
        let hint_id = artist_id.clone();
        self.spawn_loading_hint_timer(
            move |app| {
                app.state.selected_artist.is_current(&hint_id)
                    && app.state.selected_artist.value().is_none()
            },
            cx,
        );
        let expected_id = artist_id.clone();
        self.spawn_scoped(
            move |host| host.artist_detail(&artist_id),
            move |app, res, cx| {
                if !app.state.selected_artist.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        app.state.selected_artist.resolve(&expected_id, detail);
                        cx.notify();
                    }
                    Err(err) => {
                        app.state.selected_artist.clear_if(&expected_id);
                        app.route_failure(&err, cx);
                    }
                }
            },
            cx,
        );
    }

    pub(crate) fn action_open_folder(
        &mut self,
        folder_id: FolderId,
        name_hint: Option<String>,
        push_history: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.connection.offline_mode {
            return;
        }
        if push_history && let Some(cur) = self.state.current_folder.value() {
            self.state.folder_history.push(cur.id.clone());
        } else if !push_history {
            let _ = self.state.folder_history.pop();
        }
        self.state.pending_folder_name = name_hint.map(|name| (folder_id.clone(), name));
        self.state.current_folder.request(folder_id.clone());
        cx.notify();
        let hint_id = folder_id.clone();
        self.spawn_loading_hint_timer(
            move |app| {
                app.state.current_folder.is_current(&hint_id)
                    && app.state.current_folder.value().is_none()
            },
            cx,
        );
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
                        app.state.pending_folder_name = None;
                        app.folders_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                    Err(err) => {
                        app.state.current_folder.clear_if(&expected_id);
                        app.state.pending_folder_name = None;
                        app.route_failure(&err, cx);
                    }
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
        let hint_id = playlist_id.clone();
        self.spawn_loading_hint_timer(
            move |app| {
                app.state.selected_playlist.is_current(&hint_id)
                    && app.state.selected_playlist.value().is_none()
            },
            cx,
        );
        let expected_id = playlist_id.clone();
        self.spawn_scoped(
            move |host| host.playlist_detail(&playlist_id),
            move |app, res, cx| {
                if !app.state.selected_playlist.is_current(&expected_id) {
                    return;
                }
                match res {
                    Ok(detail) => {
                        app.state.selected_playlist.resolve(&expected_id, detail);
                        app.playlist_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                    Err(err)
                        if app.state.connection.offline_mode
                            && err.recovery == RecoveryKind::Offline =>
                    {
                        app.state.selected_playlist.clear_if(&expected_id);
                        app.state.show_toast(ToastRecovery {
                            sphere_mode: SphereMode::Offline,
                            title: "Playlist not cached offline".to_owned(),
                            detail: "Connect to the server to load this playlist's tracks."
                                .to_owned(),
                            actions: vec![RecoveryAction::Dismiss],
                        });
                        app.sync_leaf_views(cx);
                        cx.notify();
                    }
                    Err(err) => {
                        app.state.selected_playlist.clear_if(&expected_id);
                        app.route_failure(&err, cx);
                    }
                }
            },
            cx,
        );
    }
}
