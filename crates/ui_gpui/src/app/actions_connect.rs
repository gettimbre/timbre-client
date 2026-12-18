//! Server discovery, TLS pin approval, connection, offline mode, and logout actions.

use crate::app::TimbreApp;
use crate::app::state::PendingTlsPrompt;
use crate::host::{ConnectParams, ConnectedSession, derive_server_id};
use crate::log_events::THEME_CHANGED;
use gpui::{Context, Window};
use std::time::Instant;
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

    pub(crate) fn action_set_reduce_motion(&mut self, reduce: bool, cx: &mut Context<Self>) {
        if self.state.reduce_motion == reduce {
            return;
        }
        self.state.reduce_motion = reduce;
        if reduce {
            self.state.stage_motion.clear();
            self.state.search_motion.clear();
            self.state.hero_flight = None;
            self.smooth_scrolls.cancel_all();
            let open = self.state.expand_open;
            self.state.expand_mounted = self
                .expand_sheet
                .update(cx, |sheet, cx| sheet.set_open(open, true, cx));
            self.state.expand_bar_dark = open;
            self.state.expand_controls_dark = open;
        }
        self.sync_leaf_views(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_probe_server(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.busy_connecting {
            return;
        }
        let base_url = self.server_url_input.read(cx).value().trim().to_owned();
        if base_url.is_empty() {
            self.state.connection.onboarding_status =
                Some("Enter a server URL to discover.".to_owned());
            cx.notify();
            return;
        }
        self.state.connection.busy_connecting = true;
        self.state.connection.onboarding_status =
            Some("Discovering server capabilities...".to_owned());
        self.state.bump_session_epoch();
        self.sync_leaf_views(cx);
        cx.notify();

        let url_clone = base_url.clone();
        self.spawn_scoped(
            move |host| host.probe_server(&url_clone),
            move |app, res, cx| {
                app.state.connection.busy_connecting = false;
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
                        app.state.connection.onboarding_auth_mode = preferred;
                        let placeholder = match preferred {
                            AuthMode::ApiKey => "Device key (tbk_...)",
                            AuthMode::Bearer => "Bearer access token",
                            AuthMode::Forwarded => "Forwarded session (no key needed)",
                        };
                        app.credential_input.update(cx, |input, cx| {
                            input.configure(placeholder, preferred != AuthMode::Forwarded, cx);
                        });
                        app.state.connection.probed_caps = Some(caps);
                        app.state.connection.onboarding_status =
                            Some("Server discovered. Enter your credential to connect.".to_owned());
                    }
                    Err(err) => {
                        app.handle_connection_failure(&err, &base_url, false);
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_connect_onboarding(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.busy_connecting {
            return;
        }
        let base_url = self.server_url_input.read(cx).value().trim().to_owned();
        if base_url.is_empty() {
            self.state.connection.onboarding_status = Some("Server URL is required.".to_owned());
            cx.notify();
            return;
        }
        let raw_cred = self.credential_input.read(cx).value().trim().to_owned();
        let auth_mode = self.state.connection.onboarding_auth_mode;
        let credential = match auth_mode {
            AuthMode::Forwarded => AuthCredential::None,
            AuthMode::ApiKey => {
                if raw_cred.is_empty() {
                    self.state.connection.onboarding_status =
                        Some("Enter your device key.".to_owned());
                    cx.notify();
                    return;
                }
                AuthCredential::ApiKey(Secret::new(raw_cred))
            }
            AuthMode::Bearer => {
                if raw_cred.is_empty() {
                    self.state.connection.onboarding_status =
                        Some("Enter your bearer token.".to_owned());
                    cx.notify();
                    return;
                }
                AuthCredential::Bearer(Secret::new(raw_cred))
            }
        };

        self.state.connection.busy_connecting = true;
        self.state.connection.onboarding_status =
            Some("Connecting and syncing catalog...".to_owned());
        self.state.bump_session_epoch();
        self.sync_leaf_views(cx);
        cx.notify();

        let url_clone = base_url.clone();
        let params = ConnectParams {
            server_id: None,
            name: None,
            base_url,
            auth_mode,
            credential,
        };
        self.spawn_scoped(
            move |host| host.connect_server(params),
            move |app, res, cx| {
                app.state.connection.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => app.handle_connection_failure(&err, &url_clone, true),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_connect_saved(&mut self, server_id: ServerId, cx: &mut Context<Self>) {
        if self.state.connection.busy_connecting {
            return;
        }
        let base_url = self
            .state
            .connection
            .saved_servers
            .iter()
            .find(|s| s.server_id == server_id)
            .map_or_else(String::new, |s| s.base_url.clone());
        self.state.connection.busy_connecting = true;
        self.state.bump_session_epoch();
        self.sync_leaf_views(cx);
        cx.notify();

        let srv = server_id.clone();
        self.spawn_scoped(
            move |host| {
                let count = host.offline_track_count(&srv);
                (host.connect_saved_server(&srv), count)
            },
            move |app, (res, offline_count), cx| {
                app.state.connection.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => {
                        app.state.connection.connected_server = None;
                        app.state.connection.recovery_server_id = Some(server_id.clone());
                        app.state.connection.recovery_offline_count = offline_count;
                        app.route_failure(&err, cx);
                        if let Some(prompt) = &mut app.state.recovery.tls_prompt {
                            prompt.server_id = server_id.clone();
                            prompt.base_url = base_url;
                            prompt.retry_connect = true;
                            prompt.retry_saved_server = Some(server_id);
                        }
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_connect_offline(&mut self, server_id: ServerId, cx: &mut Context<Self>) {
        if self.state.connection.busy_connecting {
            return;
        }
        self.state.connection.busy_connecting = true;
        self.state.bump_session_epoch();
        self.sync_leaf_views(cx);
        cx.notify();

        self.spawn_scoped(
            move |host| host.connect_offline(&server_id),
            |app, res, cx| {
                app.state.connection.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_trust_tls_pin(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.state.recovery.tls_prompt.take() else {
            return;
        };
        self.sync_leaf_views(cx);
        cx.notify();

        let server_id = prompt.server_id;
        let host_port = prompt.mismatch.host_port;
        let sha256 = prompt.mismatch.observed_sha256;
        let retry_connect = prompt.retry_connect;
        let retry_saved_server = prompt.retry_saved_server;

        self.spawn_scoped(
            move |host| host.trust_tls_pin(&server_id, &host_port, &sha256),
            move |app, saved, cx| match saved {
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
            },
            cx,
        );
    }

    pub(crate) fn action_logout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.state.connection.connected_server.take() else {
            return;
        };
        self.teardown_session(window, cx);
        let server_id = server.server_id;
        self.spawn_scoped(
            move |host| host.logout(&server_id),
            |app, res, cx| {
                app.state.connection.saved_servers = app.host.saved_servers();
                if let Err(err) = res {
                    app.state.connection.onboarding_status = Some(format!(
                        "Signed out, but credential cleanup failed: {}",
                        err.public_message
                    ));
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn on_connected_session(
        &mut self,
        session: ConnectedSession,
        cx: &mut Context<Self>,
    ) {
        let switched_server = self
            .state
            .connection
            .last_art_server_id
            .as_ref()
            .is_some_and(|prev| prev != &session.server.server_id);
        if switched_server {
            // Connecting to a different server after reconnect-device must drop
            // the previous server's queue, catalog, playback, lyrics, and art.
            self.teardown_server_state(None, cx);
        } else {
            self.art_cache.update(cx, |cache, _| cache.clear_missing());
        }
        self.state.connection.reset_transient_jobs();
        self.state.playback.scan_poll_ticks = 0;
        self.state.connection.last_art_server_id = Some(session.server.server_id.clone());
        self.credential_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.state.connection.connected_server = Some(session.server);
        self.state.connection.recovery_server_id = None;
        self.state.connection.recovery_offline_count = 0;
        self.state.connection.offline_mode = session.offline;
        if session.offline {
            self.state.catalog.folder_roots.clear();
            self.state.current_folder.clear();
            self.state.folder_history.clear();
            self.state.sources.providers.clear();
            self.state.sources.reconcile_with_providers();
            if matches!(
                self.state.route,
                crate::app::state::Route::Sources | crate::app::state::Route::Home
            ) {
                let _ = self
                    .state
                    .apply_route(crate::app::state::Route::Albums { detail: None });
            }
        }
        self.state.connection.last_sync = session.sync;
        self.state.connection.saved_servers = self.host.saved_servers();
        self.state.recovery.full_page = None;
        self.state.clear_toast();
        self.refresh_server_updates(cx);
        self.handle_saved_crashes(cx);
        self.state.connection.onboarding_status = None;
        self.state.needs_root_focus = true;
        self.sync_sidebar_rail(Instant::now(), cx);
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
    ) {
        if let Some(mismatch) = err.tls_mismatch.clone() {
            let ctx = RecoveryContext {
                tls_fingerprint: Some(mismatch.observed_sha256.clone()),
                tls_cert_rotated: mismatch.previous_sha256.is_some(),
                ..RecoveryContext::default()
            };
            if let RecoverySurface::TlsDialog(dialog) = RecoveryRouter::route(err, &ctx) {
                self.state.needs_root_focus = true;
                self.state.recovery.tls_prompt = Some(PendingTlsPrompt {
                    server_id: derive_server_id(base_url),
                    base_url: base_url.to_owned(),
                    mismatch,
                    dialog,
                    retry_connect,
                    retry_saved_server: None,
                });
                self.state.connection.onboarding_status = None;
                return;
            }
        }
        self.state.connection.onboarding_status = Some(err.public_message.clone());
    }
}
