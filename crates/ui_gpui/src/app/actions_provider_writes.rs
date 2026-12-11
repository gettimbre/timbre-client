//! Optimistic provider library writes: likes on tracks, albums, and artists,
//! and track additions to or removals from provider playlists. Each write
//! updates the UI first and rolls back with a toast when the server refuses.

use crate::app::TimbreApp;
use crate::app::state::remote::RemoteRef;
use gpui::Context;
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    ClientFailure, EntityKind, PageQuery, ProviderItem, RecoveryKind, SphereMode,
};

impl TimbreApp {
    fn provider_display_name(&self, provider: &str) -> String {
        self.state
            .sources
            .provider(provider)
            .map_or_else(|| provider.to_owned(), |p| p.display_name.clone())
    }

    fn report_write_failure(&mut self, title: String, err: &ClientFailure, cx: &mut Context<Self>) {
        if err.recovery == RecoveryKind::ProviderAuthRequired {
            self.route_failure(err, cx);
            return;
        }
        self.state.show_toast(ToastRecovery {
            sphere_mode: SphereMode::Drifting,
            title,
            detail: err.public_message.clone(),
            actions: vec![RecoveryAction::Dismiss],
        });
    }

    /// Flip the provider like of `item_id` and roll back if the write fails.
    pub(crate) fn action_toggle_provider_like(
        &mut self,
        item_id: String,
        kind: EntityKind,
        server_flag: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let Some(provider) = self
            .state
            .sources
            .provider_with(&item_id, capability::LIBRARY_WRITE)
        else {
            return;
        };
        let Some(next) = self.state.sources.remote.likes.begin(&item_id, server_flag) else {
            return;
        };
        cx.notify();
        let name = self.provider_display_name(&provider);
        let id = item_id.clone();
        self.spawn_scoped(
            move |host| host.provider_set_like(&provider, &id, kind, next),
            move |app, res, cx| {
                match res {
                    Ok(()) => app.state.sources.remote.likes.commit(&item_id),
                    Err(err) => {
                        app.state.sources.remote.likes.rollback(&item_id, next);
                        let verb = if next { "like" } else { "unlike" };
                        app.report_write_failure(format!("Couldn't {verb} on {name}"), &err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Load the provider's own playlists for the add-to-playlist picker.
    pub(crate) fn ensure_provider_playlist_targets(
        &mut self,
        provider: String,
        cx: &mut Context<Self>,
    ) {
        if !self
            .state
            .sources
            .supports(&provider, capability::LIBRARY_WRITE)
            || self
                .state
                .sources
                .remote
                .playlist_targets
                .as_ref()
                .is_some_and(|(p, _)| *p == provider)
        {
            return;
        }
        let pid = provider.clone();
        self.spawn_scoped(
            move |host| host.provider_collections(&pid, &PageQuery::default()),
            move |app, res, cx| {
                if let Ok(page) = res {
                    let playlists = page
                        .items
                        .into_iter()
                        .filter(|i| i.kind == EntityKind::Playlist)
                        .collect();
                    app.state.sources.remote.playlist_targets = Some((provider, playlists));
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Add `item` to a provider playlist, showing it in the open collection at once.
    pub(crate) fn action_add_to_provider_playlist(
        &mut self,
        playlist: ProviderItem,
        item: ProviderItem,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = RemoteRef::parse(&playlist.id) else {
            return;
        };
        let sources = &mut self.state.sources;
        sources.playlist_picker_item = None;
        sources.picker_motion.clear();
        let shown_inline = sources.open_collection_wire_id().as_deref() == Some(&playlist.id)
            && !sources.collection_items.iter().any(|i| i.id == item.id);
        if shown_inline {
            sources.collection_items.push(item.clone());
        }
        cx.notify();
        let track_ids = vec![item.id.clone()];
        let pl_id = playlist.id.clone();
        self.spawn_scoped(
            move |host| host.provider_playlist_tracks(&target.provider, &pl_id, &track_ids, true),
            move |app, res, cx| {
                match res {
                    Ok(()) => app.state.show_toast(ToastRecovery {
                        sphere_mode: SphereMode::Exploring,
                        title: format!("Added to {}", playlist.title),
                        detail: format!("\"{}\" is in the playlist now.", item.title),
                        actions: vec![RecoveryAction::Dismiss],
                    }),
                    Err(err) => {
                        if shown_inline {
                            let _ = app.state.sources.take_collection_item(&item.id);
                        }
                        let title = format!("Couldn't add to {}", playlist.title);
                        app.report_write_failure(title, &err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Remove `item_id` from the open provider playlist; it reappears in place on failure.
    pub(crate) fn action_remove_from_provider_playlist(
        &mut self,
        item_id: String,
        cx: &mut Context<Self>,
    ) {
        let sources = &mut self.state.sources;
        let Some(pl_id) = sources.open_collection_wire_id() else {
            return;
        };
        let Some(target) = RemoteRef::parse(&pl_id) else {
            return;
        };
        if !sources.supports(&target.provider, capability::LIBRARY_WRITE) {
            return;
        }
        let title = sources
            .selected_collection
            .as_ref()
            .map_or_default(|(_, t)| t.clone());
        let Some((pos, removed)) = sources.take_collection_item(&item_id) else {
            return;
        };
        cx.notify();
        let track_ids = vec![item_id];
        let req_pl = pl_id.clone();
        self.spawn_scoped(
            move |host| host.provider_playlist_tracks(&target.provider, &req_pl, &track_ids, false),
            move |app, res, cx| {
                if let Err(err) = res {
                    if app.state.sources.open_collection_wire_id().as_deref() == Some(&pl_id) {
                        app.state.sources.restore_collection_item(pos, removed);
                    }
                    app.report_write_failure(format!("Couldn't remove from {title}"), &err, cx);
                    cx.notify();
                }
            },
            cx,
        );
    }
}
