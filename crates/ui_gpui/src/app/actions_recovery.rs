//! Sync, library scan, failure-to-recovery routing, and recovery button actions.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::log_events::RECOVERY_ACTION;
use gpui::{Context, Window};
use std::time::Instant;
use timbre_client_core::{RecoveryAction, RecoveryRouter};
use timbre_client_kernel::{ClientFailure, Level, LogValue};

impl TimbreApp {
    pub(crate) fn action_sync_now(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.busy_syncing || self.state.connection.offline_mode {
            return;
        }
        self.state.connection.busy_syncing = true;
        self.sync_leaf_views(cx);
        cx.notify();
        self.spawn_scoped(
            move |host| host.sync_now(),
            |app, res, cx| {
                app.state.connection.busy_syncing = false;
                match res {
                    Ok(summary) => {
                        app.state.connection.last_sync = Some(summary);
                        app.state.recovery.full_page = None;
                        app.action_refresh_library(cx);
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_trigger_scan(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.state.connection.offline_mode {
            return;
        }
        self.state.connection.busy_scanning = true;
        self.sync_leaf_views(cx);
        cx.notify();
        self.spawn_scoped(
            move |host| host.trigger_scan(full),
            |app, res, cx| {
                match res {
                    Ok(status) => {
                        app.state.connection.busy_scanning = status.scanning;
                        app.state.recovery.folder_banner =
                            RecoveryRouter::scan_unreadable_banner(status.unreadable);
                        app.state.connection.scan_status = Some(status);
                        app.action_sync_now(cx);
                    }
                    Err(err) => {
                        app.state.connection.busy_scanning = false;
                        app.route_failure(&err, cx);
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_handle_recovery(
        &mut self,
        action: &RecoveryAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host.logger().emit(
            Level::Info,
            RECOVERY_ACTION,
            &[("action", format!("{action:?}").as_str().log_value())],
        );
        match action {
            RecoveryAction::RetryConnection => {
                self.state.recovery.full_page = None;
                self.state.clear_toast();
                let target_id = self
                    .state
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.state.connection.recovery_server_id.clone());
                if let Some(server_id) = target_id {
                    self.action_connect_saved(server_id, cx);
                } else {
                    self.action_sync_now(cx);
                }
            }
            RecoveryAction::PlayOffline { .. } => {
                self.state.recovery.full_page = None;
                let target_id = self
                    .state
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.state.connection.recovery_server_id.clone())
                    .or_else(|| {
                        self.state
                            .connection
                            .saved_servers
                            .first()
                            .map(|s| s.server_id.clone())
                    });
                if let Some(server_id) = target_id {
                    self.action_connect_offline(server_id, cx);
                }
            }
            RecoveryAction::SwitchServer | RecoveryAction::SwitchAccount => {
                self.teardown_session(window, cx);
            }
            RecoveryAction::ReconnectDevice => {
                self.handle_reconnect_device(cx);
            }
            RecoveryAction::ScanLibrary | RecoveryAction::RetryScan => {
                self.state.recovery.full_page = None;
                self.action_trigger_scan(false, cx);
            }
            RecoveryAction::BackToAlbums => {
                self.navigate(Route::Albums { detail: None }, Some(window), cx);
            }
            RecoveryAction::ClearSearch => {
                self.state.recovery.full_page = None;
                self.state.search_query.clear();
                self.state.catalog.cached_search = None;
                self.search_input
                    .update(cx, |input, cx| input.set_value("", cx));
                self.sync_leaf_views(cx);
                cx.notify();
            }
            RecoveryAction::RetryLossless => self.action_retry_lossless(cx),
            RecoveryAction::Dismiss => {
                self.state.clear_toast();
                cx.notify();
            }
            RecoveryAction::InspectSkipped => {
                self.navigate(Route::Folders, Some(window), cx);
            }
            RecoveryAction::TrustServer => self.action_trust_tls_pin(cx),
            RecoveryAction::Cancel => {
                self.state.recovery.tls_prompt = None;
                self.state.needs_root_focus = true;
                self.sync_leaf_views(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn route_failure(&mut self, failure: &ClientFailure, cx: &mut Context<Self>) {
        let fallback_url = self
            .state
            .connection
            .connected_server
            .as_ref()
            .map(|s| s.base_url.clone())
            .or_else(|| {
                self.state
                    .connection
                    .recovery_server_id
                    .as_ref()
                    .and_then(|id| {
                        self.state
                            .connection
                            .saved_servers
                            .iter()
                            .find(|s| &s.server_id == id)
                            .map(|s| s.base_url.clone())
                    })
            })
            .unwrap_or_else(|| "https://127.0.0.1:4533".to_owned());
        self.state
            .apply_failure(failure, &fallback_url, Instant::now());
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn handle_reconnect_device(&mut self, cx: &mut Context<Self>) {
        self.state.recovery.full_page = None;
        let pos = self
            .state
            .playback
            .pending_resume_ms
            .unwrap_or_else(|| self.host.clock().position_ms());
        self.state.playback.pending_resume_ms = (pos > 0).then_some(pos);
        let url = self
            .state
            .connection
            .connected_server
            .as_ref()
            .map(|s| s.base_url.clone())
            .or_else(|| {
                self.state
                    .connection
                    .recovery_server_id
                    .as_ref()
                    .and_then(|id| {
                        self.state
                            .connection
                            .saved_servers
                            .iter()
                            .find(|s| &s.server_id == id)
                            .map(|s| s.base_url.clone())
                    })
            });
        if let Some(url) = url {
            self.server_url_input
                .update(cx, |input, cx| input.set_value(url, cx));
        }
        self.state.connection.connected_server = None;
        self.state.needs_root_focus = true;
        self.state.connection.onboarding_status = Some(
            "Your playback queue and position are preserved. Enter a device key to reconnect."
                .to_owned(),
        );
        self.sync_leaf_views(cx);
        cx.notify();
    }
}
