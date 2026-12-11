//! External provider status refresh, account linking/unlinking, and remote
//! collection browsing actions. Scoped remote search and item mutations live in
//! `actions_sources_items.rs`.

use crate::app::TimbreApp;
use crate::app::motion::{
    LOADING_HINT_DELAY, SEARCH_BODY_OMEGA, STAGE_ALBUM_BACK_OMEGA, STAGE_ALBUM_OPEN_OMEGA,
    STAGE_TAB_OMEGA,
};
use crate::app::state::{ActiveLinkFlow, Route};
use gpui::{ClipboardItem, Context, Timer};
use std::time::{Duration, Instant};
use timbre_client_kernel::{LinkCompletion, LinkStart, PageQuery, RecoveryKind, Secret};

impl TimbreApp {
    /// Refresh configured external providers from the connected server without
    /// blocking local SQLite catalog rendering.
    pub(crate) fn action_refresh_providers(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.offline_mode {
            return;
        }
        self.spawn_scoped(
            move |host| host.list_providers(),
            |app, res, cx| {
                if app.state.connection.offline_mode {
                    return;
                }
                if let Ok(providers) = res {
                    app.state.sources.providers = providers;
                    app.state.sources.reconcile_with_providers();
                    if !app.state.sources.has_providers() && app.state.route == Route::Sources {
                        let _ = app.state.apply_route(Route::Albums { detail: None });
                    }
                    app.sync_sidebar_rail(Instant::now(), cx);
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Start the server-orchestrated account link flow for `provider_id`.
    pub(crate) fn action_begin_provider_link(
        &mut self,
        provider_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.state.connection.offline_mode {
            return;
        }
        let display_name = self
            .state
            .sources
            .provider(&provider_id)
            .map_or_else(|| provider_id.clone(), |p| p.display_name.clone());
        let pid = provider_id.clone();
        self.spawn_scoped(
            move |host| host.begin_provider_link(&pid, None),
            move |app, res, cx| match res {
                Ok(start) => {
                    match &start {
                        LinkStart::OAuthUrl { .. } => {
                            app.provider_link_input.update(cx, |input, cx| {
                                input.set_value("", cx);
                                input.configure("Paste authorization code", false, cx);
                            });
                        }
                        LinkStart::TokenPrompt { .. } => {
                            app.provider_link_input.update(cx, |input, cx| {
                                input.set_value("", cx);
                                input.configure("Paste access token", true, cx);
                            });
                        }
                        LinkStart::DeviceCode { .. } => {
                            app.provider_link_input
                                .update(cx, |input, cx| input.set_value("", cx));
                        }
                    }
                    app.state.sources.active_link = Some(ActiveLinkFlow {
                        provider_id,
                        display_name,
                        start,
                        submitting: false,
                        error: None,
                        copied_until: None,
                    });
                    app.state.sources.needs_link_focus =
                        app.state.sources.active_link_needs_input();
                    let reduce = app.state.reduce_motion;
                    app.state.sources.link_flow_motion.trigger(
                        8.0,
                        0.28,
                        SEARCH_BODY_OMEGA,
                        reduce,
                    );
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    /// Submit the active provider account-linking step to the server.
    pub(crate) fn action_complete_provider_link(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = self.state.sources.active_link.as_mut() else {
            return;
        };
        if flow.submitting {
            return;
        }
        let raw_input = self.provider_link_input.read(cx).value().trim().to_owned();
        let completion = match &flow.start {
            LinkStart::OAuthUrl { state, .. } => {
                if raw_input.is_empty() {
                    flow.error = Some("Enter the authorization code to complete linking.".into());
                    cx.notify();
                    return;
                }
                LinkCompletion {
                    method: "oauth_pkce".to_owned(),
                    secret: Secret::new(raw_input),
                    state: Some(state.clone()),
                }
            }
            LinkStart::DeviceCode { poll_token, .. } => LinkCompletion {
                method: "device_code".to_owned(),
                secret: Secret::new(poll_token.clone()),
                state: None,
            },
            LinkStart::TokenPrompt { .. } => {
                if raw_input.is_empty() {
                    flow.error = Some("Paste a token to connect this source.".into());
                    cx.notify();
                    return;
                }
                LinkCompletion {
                    method: "token".to_owned(),
                    secret: Secret::new(raw_input),
                    state: None,
                }
            }
        };
        flow.submitting = true;
        flow.error = None;
        let pid = flow.provider_id.clone();
        cx.notify();

        self.spawn_scoped(
            move |host| host.complete_provider_link(&pid, &completion),
            move |app, res, cx| match res {
                Ok(updated) => {
                    app.state.sources.active_link = None;
                    app.state.sources.link_flow_motion.clear();
                    app.state.sources.needs_link_focus = false;
                    app.provider_link_input
                        .update(cx, |input, cx| input.set_value("", cx));
                    app.state.needs_root_focus = true;
                    if let Some(slot) = app
                        .state
                        .sources
                        .providers
                        .iter_mut()
                        .find(|p| p.id == updated.id)
                    {
                        *slot = updated;
                    }
                    app.action_refresh_providers(cx);
                    app.action_sync_now(cx);
                    cx.notify();
                }
                Err(err) => {
                    if let Some(active) = app.state.sources.active_link.as_mut() {
                        active.submitting = false;
                        active.error = Some(err.public_message.clone());
                    }
                    if err.recovery != RecoveryKind::ProviderAuthRequired {
                        app.route_failure(&err, cx);
                    }
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Dismiss the inline provider link form and restore root keyboard focus.
    pub(crate) fn action_cancel_provider_link(&mut self, cx: &mut Context<Self>) {
        self.state.sources.active_link = None;
        self.state.sources.link_flow_motion.clear();
        self.state.sources.needs_link_focus = false;
        self.provider_link_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.state.needs_root_focus = true;
        cx.notify();
    }

    /// Copy an OAuth URL or device code to the clipboard with a 1.5 s `"Copied"` cue.
    pub(crate) fn action_copy_link_value(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        let until = Instant::now() + Duration::from_millis(1_500);
        if let Some(flow) = self.state.sources.active_link.as_mut() {
            flow.copied_until = Some(until);
        }
        cx.notify();
        let epoch = self.state.session_epoch;
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(1_550)).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch {
                    return;
                }
                if let Some(flow) = app.state.sources.active_link.as_mut()
                    && flow.copied_until == Some(until)
                {
                    flow.copied_until = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Unlink the active user's account for `provider_id` and re-sync entities.
    pub(crate) fn action_unlink_provider(&mut self, provider_id: String, cx: &mut Context<Self>) {
        let pid = provider_id.clone();
        self.spawn_scoped(
            move |host| host.unlink_provider(&pid),
            move |app, res, cx| match res {
                Ok(()) => {
                    if app.state.sources.selected_provider.as_deref() == Some(&provider_id) {
                        app.state.sources.selected_provider = None;
                        app.state.sources.collections.clear();
                        app.state.sources.selected_collection = None;
                        app.state.sources.collection_items.clear();
                        app.state.sources.loading_collections = false;
                        app.state.sources.loading_collections_since = None;
                        app.state.sources.collections_motion.clear();
                    }
                    if let Some(slot) = app
                        .state
                        .sources
                        .providers
                        .iter_mut()
                        .find(|p| p.id == provider_id)
                    {
                        slot.account_linked = false;
                        slot.account_display = None;
                    }
                    app.action_refresh_providers(cx);
                    app.action_sync_now(cx);
                    cx.notify();
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    /// Load remote collections (playlists/libraries) for `provider_id`.
    pub(crate) fn action_browse_provider_collections(
        &mut self,
        provider_id: String,
        cx: &mut Context<Self>,
    ) {
        let backing_out = self.state.sources.selected_provider.as_deref() == Some(&provider_id)
            && self.state.sources.selected_collection.is_some();
        self.state.sources.collections_seq = self.state.sources.collections_seq.wrapping_add(1);
        let req_seq = self.state.sources.collections_seq;
        self.state.sources.selected_provider = Some(provider_id.clone());
        self.state.sources.selected_collection = None;
        self.state.sources.collections.clear();
        self.state.sources.collection_items.clear();
        self.state.sources.loading_collections = true;
        self.state.sources.loading_collections_since = Some(Instant::now());
        self.state.sources.playlist_picker_item = None;
        self.state.sources.picker_motion.clear();
        let (dy, omega) = if backing_out {
            (-10.0, STAGE_ALBUM_BACK_OMEGA)
        } else {
            (10.0, STAGE_TAB_OMEGA)
        };
        let reduce = self.state.reduce_motion;
        self.state
            .sources
            .collections_motion
            .trigger(dy, 0.30, omega, reduce);
        self.schedule_sources_loading_hint(req_seq, cx);
        cx.notify();

        self.spawn_scoped(
            move |host| host.provider_collections(&provider_id, &PageQuery::default()),
            move |app, res, cx| {
                if app.state.sources.collections_seq != req_seq {
                    return;
                }
                app.state.sources.loading_collections = false;
                app.state.sources.loading_collections_since = None;
                match res {
                    Ok(page) => app.state.sources.collections = page.items,
                    Err(err) => app.route_failure(&err, cx),
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Load tracks inside one remote collection on `provider_id`.
    pub(crate) fn action_open_provider_collection(
        &mut self,
        provider_id: String,
        collection_id: String,
        title: String,
        cx: &mut Context<Self>,
    ) {
        self.state.sources.collections_seq = self.state.sources.collections_seq.wrapping_add(1);
        let req_seq = self.state.sources.collections_seq;
        self.state.sources.selected_collection = Some((collection_id.clone(), title));
        self.state.sources.collection_items.clear();
        self.state.sources.loading_collections = true;
        self.state.sources.loading_collections_since = Some(Instant::now());
        self.state.sources.playlist_picker_item = None;
        self.state.sources.picker_motion.clear();
        let reduce = self.state.reduce_motion;
        self.state
            .sources
            .collections_motion
            .trigger(12.0, 0.32, STAGE_ALBUM_OPEN_OMEGA, reduce);
        self.schedule_sources_loading_hint(req_seq, cx);
        cx.notify();

        self.spawn_scoped(
            move |host| {
                host.provider_collection_items(&provider_id, &collection_id, &PageQuery::default())
            },
            move |app, res, cx| {
                if app.state.sources.collections_seq != req_seq {
                    return;
                }
                app.state.sources.loading_collections = false;
                app.state.sources.loading_collections_since = None;
                match res {
                    Ok(page) => app.state.sources.collection_items = page.items,
                    Err(err) => app.route_failure(&err, cx),
                }
                cx.notify();
            },
            cx,
        );
    }

    fn schedule_sources_loading_hint(&self, req_seq: u64, cx: &mut Context<Self>) {
        let epoch = self.state.session_epoch;
        cx.spawn(async move |this, cx| {
            Timer::after(LOADING_HINT_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch == epoch
                    && app.state.sources.collections_seq == req_seq
                    && app.state.sources.loading_collections
                {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
