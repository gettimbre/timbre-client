//! Server discovery, TLS pin approval, connection, offline mode, and logout actions.

use crate::app::TimbreApp;
use crate::app::state::PendingTlsPrompt;
use crate::host::{ConnectParams, ConnectedSession, derive_server_id};
use crate::log_events::THEME_CHANGED;
use gpui::{Context, Window};
use std::sync::Arc;
use timbre_client_core::{RecoveryContext, RecoveryRouter, RecoverySurface};
use timbre_client_kernel::{
    AuthCredential, AuthMode, ClientFailure, Level, LogValue, Secret, ServerId, ThemeMode,
};

impl TimbreApp {
    pub(crate) fn action_set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        if self.state.theme == theme {
            return;
        }
        self.state.theme = theme;
        self.host.logger().emit(
            Level::Info,
            THEME_CHANGED,
            &[("theme", theme.label().log_value())],
        );
        self.sync_leaf_views(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_probe_server(&mut self, cx: &mut Context<Self>) {
        let base_url = self.server_url_input.read(cx).value().trim().to_owned();
        if base_url.is_empty() {
            self.state.onboarding_status = Some("Enter a server URL to discover.".to_owned());
            cx.notify();
            return;
        }
        self.state.busy_connecting = true;
        self.state.onboarding_status = Some("Discovering server capabilities...".to_owned());
        self.sync_leaf_views(cx);
        cx.notify();

        let host = Arc::clone(&self.host);
        let url_clone = base_url.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.probe_server(&url_clone) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy_connecting = false;
                match res {
                    Ok(caps) => {
                        let preferred = if caps.auth_modes.contains(&AuthMode::ApiKey) {
                            AuthMode::ApiKey
                        } else if caps.auth_modes.contains(&AuthMode::Bearer) {
                            AuthMode::Bearer
                        } else if caps.auth_modes.contains(&AuthMode::Forwarded) {
                            AuthMode::Forwarded
                        } else {
                            AuthMode::ApiKey
                        };
                        app.state.onboarding_auth_mode = preferred;
                        let placeholder = match preferred {
                            AuthMode::ApiKey => "Device key (tbk_...)",
                            AuthMode::Bearer => "Bearer access token",
                            AuthMode::Forwarded => "Forwarded session (no key needed)",
                        };
                        app.credential_input.update(cx, |input, cx| {
                            input.configure(placeholder, preferred != AuthMode::Forwarded, cx);
                        });
                        app.state.probed_caps = Some(caps);
                        app.state.onboarding_status =
                            Some("Server discovered. Enter your credential to connect.".to_owned());
                    }
                    Err(err) => {
                        app.handle_connection_failure(&err, &base_url, false, cx);
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_connect_onboarding(&mut self, cx: &mut Context<Self>) {
        let base_url = self.server_url_input.read(cx).value().trim().to_owned();
        if base_url.is_empty() {
            self.state.onboarding_status = Some("Server URL is required.".to_owned());
            cx.notify();
            return;
        }
        let raw_cred = self.credential_input.read(cx).value().trim().to_owned();
        let auth_mode = self.state.onboarding_auth_mode;
        let credential = match auth_mode {
            AuthMode::Forwarded => AuthCredential::None,
            AuthMode::ApiKey => {
                if raw_cred.is_empty() {
                    self.state.onboarding_status = Some("Enter your device key.".to_owned());
                    cx.notify();
                    return;
                }
                AuthCredential::ApiKey(Secret::new(raw_cred))
            }
            AuthMode::Bearer => {
                if raw_cred.is_empty() {
                    self.state.onboarding_status = Some("Enter your bearer token.".to_owned());
                    cx.notify();
                    return;
                }
                AuthCredential::Bearer(Secret::new(raw_cred))
            }
        };

        self.state.busy_connecting = true;
        self.state.onboarding_status = Some("Connecting and syncing catalog...".to_owned());
        self.sync_leaf_views(cx);
        cx.notify();

        let host = Arc::clone(&self.host);
        let url_clone = base_url.clone();
        let params = ConnectParams {
            server_id: None,
            name: None,
            base_url: url_clone.clone(),
            auth_mode,
            credential,
        };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.connect_server(params) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => app.handle_connection_failure(&err, &url_clone, true, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_connect_saved(&mut self, server_id: ServerId, cx: &mut Context<Self>) {
        let base_url = self
            .state
            .saved_servers
            .iter()
            .find(|s| s.server_id == server_id)
            .map_or_else(String::new, |s| s.base_url.clone());
        self.state.busy_connecting = true;
        self.sync_leaf_views(cx);
        cx.notify();

        let host = Arc::clone(&self.host);
        let srv = server_id.clone();
        cx.spawn(async move |this, cx| {
            let (res, offline_count) = cx
                .background_executor()
                .spawn(async move {
                    let count = host.offline_track_count(&srv);
                    (host.connect_saved_server(&srv), count)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => {
                        // Never claim `connected_server = Some(...)` on error; remember the
                        // target id and offline count so recovery actions stay accurate.
                        app.state.connected_server = None;
                        app.state.recovery_server_id = Some(server_id.clone());
                        app.state.recovery_offline_count = offline_count;
                        app.route_failure(&err, cx);
                        if let Some(prompt) = &mut app.state.tls_prompt {
                            prompt.server_id = server_id.clone();
                            prompt.base_url = base_url;
                            prompt.retry_connect = true;
                            prompt.retry_saved_server = Some(server_id);
                        }
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_connect_offline(&mut self, server_id: ServerId, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.connect_offline(&server_id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_trust_tls_pin(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.state.tls_prompt.take() else {
            return;
        };
        let host = Arc::clone(&self.host);
        let server_id = prompt.server_id;
        let host_port = prompt.mismatch.host_port;
        let sha256 = prompt.mismatch.observed_sha256;
        let retry_connect = prompt.retry_connect;
        let retry_saved_server = prompt.retry_saved_server;

        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { host.trust_tls_pin(&server_id, &host_port, &sha256) })
                .await;
            let _ = this.update(cx, |app, cx| match saved {
                Ok(()) => {
                    if let Some(saved_id) = retry_saved_server {
                        app.action_connect_saved(saved_id, cx);
                    } else if retry_connect {
                        app.action_connect_onboarding(cx);
                    } else {
                        app.action_probe_server(cx);
                    }
                }
                Err(err) => app.route_failure(&err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn action_logout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.state.connected_server.take() else {
            return;
        };
        let _ = self.host.stop();
        self.host.set_stopped_clock(0, 0);
        self.playback.queue_mut().set_queue(Vec::new(), None, 1);
        self.playback.clear_active_track();
        self.state.reset_server_data();
        self.sync_clock_labels(0, 0, cx);
        self.credential_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.art_cache
            .update(cx, |cache, cx| cache.clear_and_drop_in(Some(window), cx));
        self.focus.focus(window);

        let host = Arc::clone(&self.host);
        let server_id = server.server_id;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.logout(&server_id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.saved_servers = app.host.saved_servers();
                if let Err(err) = res {
                    app.state.onboarding_status = Some(format!(
                        "Signed out, but credential cleanup failed: {}",
                        err.public_message
                    ));
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn on_connected_session(
        &mut self,
        session: ConnectedSession,
        cx: &mut Context<Self>,
    ) {
        let switched_server = self
            .state
            .connected_server
            .as_ref()
            .is_some_and(|prev| prev.server_id != session.server.server_id);
        if switched_server {
            self.art_cache
                .update(cx, |cache, cx| cache.clear_and_drop(cx));
        } else {
            self.art_cache.update(cx, |cache, _| cache.clear_missing());
        }
        self.credential_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.state.connected_server = Some(session.server);
        self.state.recovery_server_id = None;
        self.state.recovery_offline_count = 0;
        self.state.offline_mode = session.offline;
        self.state.last_sync = session.sync;
        self.state.saved_servers = self.host.saved_servers();
        self.state.full_page_recovery = None;
        self.state.onboarding_status = None;
        self.state.needs_root_focus = true;
        self.action_refresh_library(cx);
        if !session.offline {
            self.action_poll_scan_status(cx);
        }
    }

    fn handle_connection_failure(
        &mut self,
        err: &ClientFailure,
        base_url: &str,
        retry_connect: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(mismatch) = err.tls_mismatch.clone() {
            let ctx = RecoveryContext {
                tls_fingerprint: Some(mismatch.observed_sha256.clone()),
                tls_cert_rotated: mismatch.previous_sha256.is_some(),
                ..RecoveryContext::default()
            };
            if let RecoverySurface::TlsDialog(dialog) = RecoveryRouter::route(err, &ctx) {
                self.state.tls_prompt = Some(PendingTlsPrompt {
                    server_id: derive_server_id(base_url),
                    base_url: base_url.to_owned(),
                    mismatch,
                    dialog,
                    retry_connect,
                    retry_saved_server: None,
                });
                self.state.onboarding_status = None;
                return;
            }
        }
        self.state.onboarding_status = Some(err.public_message.clone());
        self.sync_leaf_views(cx);
    }
}
