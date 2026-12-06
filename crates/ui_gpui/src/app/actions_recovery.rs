//! Sync, library scan, failure-to-recovery routing, and recovery button actions.

use crate::app::TimbreApp;
use crate::app::state::NavSection;
use crate::log_events::RECOVERY_ACTION;
use gpui::{Context, Window};
use std::sync::Arc;
use timbre_client_core::{RecoveryAction, RecoveryRouter};
use timbre_client_kernel::{ClientFailure, Level, LogValue};

impl TimbreApp {
    pub(crate) fn action_sync_now(&mut self, cx: &mut Context<Self>) {
        if self.state.busy_syncing || self.state.offline_mode {
            return;
        }
        self.state.busy_syncing = true;
        self.sync_leaf_views(cx);
        cx.notify();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.sync_now() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy_syncing = false;
                match res {
                    Ok(summary) => {
                        app.state.last_sync = Some(summary);
                        app.state.full_page_recovery = None;
                        app.action_refresh_library(cx);
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn action_trigger_scan(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.state.offline_mode {
            return;
        }
        self.state.busy_scanning = true;
        self.sync_leaf_views(cx);
        cx.notify();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.trigger_scan(full) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(status) => {
                        app.state.busy_scanning = status.scanning;
                        app.state.folder_banner =
                            RecoveryRouter::scan_unreadable_banner(status.unreadable);
                        app.state.scan_status = Some(status);
                        app.action_sync_now(cx);
                    }
                    Err(err) => {
                        app.state.busy_scanning = false;
                        app.route_failure(&err, cx);
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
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
                self.state.full_page_recovery = None;
                self.state.toast_recovery = None;
                let target_id = self
                    .state
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.state.recovery_server_id.clone());
                if let Some(server_id) = target_id {
                    self.action_connect_saved(server_id, cx);
                } else {
                    self.action_sync_now(cx);
                }
            }
            RecoveryAction::PlayOffline { .. } => {
                self.state.full_page_recovery = None;
                let target_id = self
                    .state
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.state.recovery_server_id.clone())
                    .or_else(|| {
                        self.state
                            .saved_servers
                            .first()
                            .map(|s| s.server_id.clone())
                    });
                if let Some(server_id) = target_id {
                    self.action_connect_offline(server_id, cx);
                }
            }
            RecoveryAction::SwitchServer | RecoveryAction::SwitchAccount => {
                self.handle_switch_server(window, cx);
            }
            RecoveryAction::ReconnectDevice => {
                self.handle_reconnect_device(cx);
            }
            RecoveryAction::ScanLibrary | RecoveryAction::RetryScan => {
                self.state.full_page_recovery = None;
                self.action_trigger_scan(false, cx);
            }
            RecoveryAction::BackToAlbums => {
                self.state.full_page_recovery = None;
                self.state.nav = NavSection::Albums;
                self.state.album_detail_open = false;
                self.state.grid_showing_detail = false;
                self.sync_leaf_views(cx);
                cx.notify();
            }
            RecoveryAction::ClearSearch => {
                self.state.full_page_recovery = None;
                self.state.search_query.clear();
                self.search_input
                    .update(cx, |input, cx| input.set_value("", cx));
                self.sync_leaf_views(cx);
                cx.notify();
            }
            RecoveryAction::RetryLossless => self.action_retry_lossless(cx),
            RecoveryAction::Dismiss => {
                self.state.toast_recovery = None;
                cx.notify();
            }
            RecoveryAction::InspectSkipped => {
                self.state.nav = NavSection::Folders;
                cx.notify();
            }
            RecoveryAction::TrustServer => self.action_trust_tls_pin(cx),
            RecoveryAction::Cancel => {
                self.state.tls_prompt = None;
                self.state.needs_root_focus = true;
                self.sync_leaf_views(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn route_failure(&mut self, failure: &ClientFailure, cx: &mut Context<Self>) {
        let fallback_url = self
            .state
            .connected_server
            .as_ref()
            .map(|s| s.base_url.clone())
            .or_else(|| {
                self.state.recovery_server_id.as_ref().and_then(|id| {
                    self.state
                        .saved_servers
                        .iter()
                        .find(|s| &s.server_id == id)
                        .map(|s| s.base_url.clone())
                })
            })
            .unwrap_or_else(|| "https://127.0.0.1:4533".to_owned());
        self.state.apply_failure(failure, &fallback_url);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn handle_switch_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.full_page_recovery = None;
        self.state.connected_server = None;
        self.state.recovery_server_id = None;
        self.state.recovery_offline_count = 0;
        self.state.offline_mode = false;
        self.state.needs_root_focus = true;
        self.art_cache
            .update(cx, |cache, cx| cache.clear_and_drop_in(Some(window), cx));
        self.focus.focus(window);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn handle_reconnect_device(&mut self, cx: &mut Context<Self>) {
        self.state.full_page_recovery = None;
        let pos = self
            .state
            .pending_resume_ms
            .unwrap_or_else(|| self.host.clock().position_ms());
        self.state.pending_resume_ms = (pos > 0).then_some(pos);
        let url = self
            .state
            .connected_server
            .as_ref()
            .map(|s| s.base_url.clone())
            .or_else(|| {
                self.state.recovery_server_id.as_ref().and_then(|id| {
                    self.state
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
        self.state.connected_server = None;
        self.state.needs_root_focus = true;
        self.state.onboarding_status = Some(
            "Your playback queue and position are preserved. Enter a device key to reconnect."
                .to_owned(),
        );
        self.sync_leaf_views(cx);
        cx.notify();
    }
}
