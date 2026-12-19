//! Scoped remote search debouncing and optimistic play, queue, favorite, and
//! playlist mutations for ephemeral `ProviderItem` results.

#[path = "actions_unified_search.rs"]
mod unified;

use crate::app::TimbreApp;
use crate::app::motion::{LOADING_HINT_DELAY, SEARCH_BODY_OMEGA};
use crate::app::state::SearchScope;
use crate::app::state::remote::RemoteRef;
use crate::scale::px;
use gpui::{Context, point};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::{
    EntityKind, FavoriteKind, PlaylistId, ProviderItem, SphereMode, TrackId,
};

const REMOTE_SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
const REMOTE_SEARCH_LIMIT: usize = 30;

impl TimbreApp {
    /// Switch the Search view scope between local `Library` and one provider.
    pub(crate) fn action_set_search_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        if self.state.sources.search_scope == scope {
            return;
        }
        let dy = match (&self.state.sources.search_scope, &scope) {
            (SearchScope::Provider(_), SearchScope::All | SearchScope::Library)
            | (SearchScope::Library, SearchScope::All) => -10.0,
            _ => 10.0,
        };
        self.state.sources.search_scope = scope;
        self.state.sources.clear_remote_search();
        self.search_scroll.set_offset(point(px(0.0), px(0.0)));
        self.trigger_search_motion_dir(dy);
        match self.state.sources.search_scope {
            SearchScope::All => self.schedule_unified_search(cx),
            SearchScope::Provider(_) => self.schedule_remote_search(cx),
            SearchScope::Library => {}
        }
        cx.notify();
    }

    /// Open the inline playlist picker strip for `item` with a gentle spring reveal.
    pub(crate) fn action_open_remote_playlist_picker(
        &mut self,
        item: ProviderItem,
        cx: &mut Context<Self>,
    ) {
        if let Some(provider) = item.id.split_once('~').map(|(p, _)| p.to_owned()) {
            self.ensure_provider_playlist_targets(provider, cx);
        }
        self.state.sources.playlist_picker_item = Some(item);
        let reduce = self.state.reduce_motion;
        self.state
            .sources
            .picker_motion
            .trigger(8.0, 0.24, SEARCH_BODY_OMEGA, reduce);
        cx.notify();
    }

    /// Debounce remote provider search by 250 ms using latest-wins sequencing.
    pub(crate) fn schedule_remote_search(&mut self, cx: &mut Context<Self>) {
        let SearchScope::Provider(provider_id) = self.state.sources.search_scope.clone() else {
            return;
        };
        self.state.sources.remote_search_seq = self.state.sources.remote_search_seq.wrapping_add(1);
        let req_seq = self.state.sources.remote_search_seq;
        let query = self.state.search_query.trim().to_owned();
        self.state.sources.remote_search_error = None;
        self.state.sources.remote_search_degraded = None;
        self.state.sources.playlist_picker_item = None;
        if query.is_empty() {
            self.state.sources.remote_search_items.clear();
            self.state.sources.remote_search_loading = false;
            self.state.sources.remote_search_started_at = None;
            self.state.sources.remote_search_query.clear();
            return;
        }
        self.state.sources.remote_search_loading = true;
        self.state.sources.remote_search_started_at = Some(Instant::now());
        self.state.sources.remote_search_query.clone_from(&query);
        let epoch = self.state.session_epoch;

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_HINT_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch == epoch
                    && app.state.sources.remote_search_seq == req_seq
                    && app.state.sources.remote_search_loading
                {
                    cx.notify();
                }
            });
        })
        .detach();

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REMOTE_SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch
                    || app.state.sources.remote_search_seq != req_seq
                {
                    return;
                }
                let pid = provider_id.clone();
                let q = query.clone();
                app.spawn_scoped(
                    move |host| host.provider_search(&pid, &q, REMOTE_SEARCH_LIMIT, 0),
                    move |app, res, cx| {
                        if app.state.sources.remote_search_seq != req_seq {
                            return;
                        }
                        let had_items = !app.state.sources.remote_search_items.is_empty();
                        app.state.sources.remote_search_loading = false;
                        app.state.sources.remote_search_started_at = None;
                        match res {
                            Ok(page) => {
                                let has_new = !page.items.is_empty();
                                app.state.sources.remote_search_items = page.items;
                                app.state.sources.remote_search_degraded = page.degraded;
                                app.state.sources.remote_search_error = None;
                                if !had_items && has_new {
                                    app.state.search_motion.trigger(
                                        6.0,
                                        0.22,
                                        SEARCH_BODY_OMEGA,
                                        app.state.reduce_motion,
                                    );
                                }
                            }
                            Err(err) => {
                                app.state.sources.remote_search_items.clear();
                                app.state.sources.remote_search_error =
                                    Some(err.public_message.clone());
                                app.route_failure(&err, cx);
                            }
                        }
                        cx.notify();
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Play an ephemeral remote item immediately: tracks play directly (caching
    /// their snapshot), while playlists and albums load their tracklists first.
    pub(crate) fn action_play_provider_item(&mut self, item: ProviderItem, cx: &mut Context<Self>) {
        match item.kind {
            EntityKind::Playlist => {
                if let Some(reference) = RemoteRef::parse(&item.id) {
                    self.action_play_remote_collection(reference, cx);
                }
                return;
            }
            EntityKind::Album => {
                if let Some(reference) = RemoteRef::parse(&item.id) {
                    self.action_play_remote_album(reference, cx);
                }
                return;
            }
            EntityKind::Artist => return,
            EntityKind::Track => {}
        }
        let Some(track) = item.to_track() else {
            return;
        };
        self.remember_entities([item.to_federated_entity()]);
        let host = Arc::clone(&self.host);
        cx.background_executor()
            .spawn(async move {
                let _ = host.remember_provider_item(&item);
            })
            .detach();
        self.action_play_tracks(vec![track], 0, false, cx);
    }

    /// Append an ephemeral remote track item to the queue, caching its entity snapshot.
    pub(crate) fn action_queue_provider_item(
        &mut self,
        item: ProviderItem,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = item.to_track() else {
            return;
        };
        self.remember_entities([item.to_federated_entity()]);
        let host = Arc::clone(&self.host);
        cx.background_executor()
            .spawn(async move {
                let _ = host.remember_provider_item(&item);
            })
            .detach();
        self.action_add_to_queue(track, cx);
    }

    /// Star or unstar a remote item, persisting an optimistic local entity
    /// snapshot BEFORE the favorite mutation so Favorites renders metadata on Frame 0.
    pub(crate) fn action_toggle_provider_item_favorite(
        &mut self,
        item: ProviderItem,
        cx: &mut Context<Self>,
    ) {
        let Ok(track_id) = TrackId::new(&item.id) else {
            return;
        };
        let next_starred = !self.state.catalog.is_track_favorite(&track_id);
        self.remember_entities([item.to_federated_entity()]);
        if next_starred {
            self.state
                .catalog
                .favorite_track_ids
                .insert(track_id.clone());
        } else {
            self.state.catalog.favorite_track_ids.remove(&track_id);
        }
        cx.notify();
        let rollback_id = track_id.clone();
        self.spawn_scoped(
            move |host| {
                let _ = host.remember_provider_item(&item);
                host.toggle_favorite(FavoriteKind::Track, &item.id, next_starred)?;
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
                    if next_starred {
                        app.state.catalog.favorite_track_ids.remove(&rollback_id);
                    } else {
                        app.state.catalog.favorite_track_ids.insert(rollback_id);
                    }
                    app.route_failure(&err, cx);
                }
            },
            cx,
        );
    }

    /// Persist a remote item snapshot and append it to an existing playlist.
    pub(crate) fn action_add_provider_item_to_playlist(
        &mut self,
        playlist_id: PlaylistId,
        playlist_name: String,
        item: ProviderItem,
        cx: &mut Context<Self>,
    ) {
        let Ok(track_id) = TrackId::new(&item.id) else {
            return;
        };
        self.state.sources.playlist_picker_item = None;
        self.remember_entities([item.to_federated_entity()]);
        cx.notify();

        let pid = playlist_id.clone();
        self.spawn_scoped(
            move |host| {
                let _ = host.remember_provider_item(&item);
                host.add_track_to_playlist(&pid, &track_id)
            },
            move |app, res, cx| match res {
                Ok(summary) => {
                    if let Some(existing) = app
                        .state
                        .catalog
                        .playlists
                        .iter_mut()
                        .find(|p| p.id == summary.id)
                    {
                        *existing = summary;
                    }
                    if app.state.selected_playlist.id() == Some(&playlist_id) {
                        app.action_select_playlist(playlist_id, cx);
                    }
                    app.state.show_toast(ToastRecovery {
                        sphere_mode: SphereMode::Exploring,
                        title: format!("Added to {playlist_name}"),
                        detail: "Saved to your playlist.".to_owned(),
                        actions: vec![RecoveryAction::Dismiss],
                    });
                    app.sync_leaf_views(cx);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }
}
