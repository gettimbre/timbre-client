//! Sync, library scan, failure-to-recovery routing, and recovery button actions.

use crate::app::TimbreApp;
use crate::app::expand_sheet::ExpandSheetView;
use crate::app::state::Route;
use crate::host::AppHost;
use crate::log_events::RECOVERY_ACTION;
use gpui::{Context, Window};
use std::sync::Arc;
use std::time::Instant;
use timbre_client_core::{RecoveryAction, RecoveryRouter};
use timbre_client_kernel::{AuthMode, ClientFailure, Level, LogValue, PlaybackState, RecoveryKind};

impl TimbreApp {
    /// Run `work` on GPUI's background executor and apply the result only if
    /// `state.session_epoch` has not changed since the task was spawned.
    pub(crate) fn spawn_scoped<T, Work, Apply>(
        &self,
        work: Work,
        apply: Apply,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        Work: FnOnce(Arc<dyn AppHost>) -> T + Send + 'static,
        Apply: FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    {
        let epoch = self.state.session_epoch;
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(host) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch {
                    return;
                }
                apply(app, result, cx);
            });
        })
        .detach();
    }

    /// Enumerate host audio output devices on a background thread.
    pub(crate) fn spawn_device_enum(&self, notify_always: bool, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.list_output_devices() })
                .await;
            if let Ok(devs) = res {
                let _ = this.update(cx, |app, cx| {
                    app.state.playback.output_devices = devs;
                    if notify_always || app.state.settings_open {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    pub(crate) fn action_sync_now(&mut self, cx: &mut Context<Self>) {
        self.run_sync_now(true, cx);
    }

    /// Sync catalog and federated entities after a provider link/unlink that
    /// already triggered `action_refresh_providers`, avoiding a duplicate fetch.
    pub(crate) fn action_sync_after_provider_change(&mut self, cx: &mut Context<Self>) {
        self.run_sync_now(false, cx);
    }

    fn run_sync_now(&mut self, refresh_providers: bool, cx: &mut Context<Self>) {
        if self.state.connection.offline_mode {
            return;
        }
        if self.state.connection.busy_syncing {
            self.state.connection.sync_queued = true;
            return;
        }
        self.state.connection.busy_syncing = true;
        self.state.connection.sync_queued = false;
        self.sync_leaf_views(cx);
        cx.notify();
        self.spawn_scoped(
            move |host| host.sync_now(),
            move |app, res, cx| {
                app.state.connection.busy_syncing = false;
                match res {
                    Ok(summary) => {
                        app.state.connection.last_sync = Some(summary);
                        app.state.recovery.full_page = None;
                        app.sync_sidebar_rail(Instant::now(), cx);
                        app.art_cache.update(cx, |cache, _| cache.clear_missing());
                        app.action_refresh_library_catalog(refresh_providers, cx);
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
                if app.state.connection.sync_queued && !app.state.connection.offline_mode {
                    app.state.connection.sync_queued = false;
                    app.action_sync_now(cx);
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
        self.state.connection.scan_poll_errors = 0;
        self.sync_leaf_views(cx);
        cx.notify();
        self.spawn_scoped(
            move |host| host.trigger_scan(full),
            |app, res, cx| {
                match res {
                    Ok(status) => {
                        let scanning = status.scanning;
                        app.state.connection.busy_scanning = scanning;
                        app.state.recovery.folder_banner =
                            RecoveryRouter::scan_unreadable_banner(status.unreadable);
                        app.state.connection.scan_status = Some(status);
                        if !scanning {
                            app.art_cache.update(cx, |cache, _| cache.clear_missing());
                            app.action_sync_now(cx);
                        }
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

    fn play_offline(&mut self, cx: &mut Context<Self>) {
        self.state.recovery.full_page = None;
        self.sync_sidebar_rail(Instant::now(), cx);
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
                self.sync_sidebar_rail(Instant::now(), cx);
                self.state.clear_toast();
                if self.state.connection.connected_server.is_some()
                    && !self.state.connection.offline_mode
                {
                    self.action_sync_now(cx);
                    return;
                }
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
            RecoveryAction::PlayOffline { .. } => self.play_offline(cx),
            RecoveryAction::SwitchServer | RecoveryAction::SwitchAccount => {
                self.teardown_session(window, cx);
            }
            RecoveryAction::ReconnectDevice => {
                self.handle_reconnect_device(cx);
            }
            RecoveryAction::ScanLibrary | RecoveryAction::RetryScan => {
                self.state.recovery.full_page = None;
                self.sync_sidebar_rail(Instant::now(), cx);
                self.action_trigger_scan(false, cx);
            }
            RecoveryAction::BackToAlbums => {
                self.navigate(Route::Albums { detail: None }, Some(window), cx);
            }
            RecoveryAction::ClearSearch => {
                self.state.recovery.full_page = None;
                self.sync_sidebar_rail(Instant::now(), cx);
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
                self.state.clear_toast();
                if self.state.route == Route::Folders {
                    self.state.recovery.folder_banner = None;
                    cx.notify();
                } else {
                    self.navigate(Route::Folders, Some(window), cx);
                }
            }
            RecoveryAction::CopyLog => self.action_copy_log(cx),
            RecoveryAction::SendReport => self.action_send_report(cx),
            RecoveryAction::SendCrashReport => self.action_send_crashes(cx),
            RecoveryAction::EnableAutoReport => {
                self.state.clear_toast();
                self.action_set_auto_report(true, cx);
            }
            RecoveryAction::TrustServer => self.action_trust_tls_pin(cx),
            RecoveryAction::OpenSources => {
                self.state.clear_toast();
                self.navigate(Route::Sources, Some(window), cx);
            }
            RecoveryAction::Cancel => {
                self.state.recovery.tls_prompt = None;
                self.state.needs_root_focus = true;
                self.sync_leaf_views(cx);
                cx.notify();
            }
        }
    }

    /// Drop a visible "link your account" toast once an account got linked.
    pub(crate) fn clear_relink_toast(&mut self) {
        let relink = self
            .state
            .recovery
            .toast
            .as_ref()
            .is_some_and(|t| t.actions.contains(&RecoveryAction::OpenSources));
        if relink {
            self.state.clear_toast();
        }
    }

    pub(crate) fn route_failure(&mut self, failure: &ClientFailure, cx: &mut Context<Self>) {
        self.log_failure_shown(failure);
        self.state.recovery.last_incident = Some(self.incident_from(failure, None));
        if failure.recovery == RecoveryKind::ProviderAuthRequired {
            if !self.state.sources.should_show_relink_toast(Instant::now()) {
                return;
            }
            self.action_refresh_providers(cx);
        } else if matches!(
            failure.server_reason.as_deref(),
            Some(
                "ip_blocked" | "bot_check" | "rate_limited" | "provider_degraded" | "auth_expired"
            )
        ) {
            self.action_refresh_providers(cx);
        }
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
        self.state.apply_failure(failure, &fallback_url);
        if !self.state.expand_mounted {
            self.expand_sheet.update(cx, ExpandSheetView::snap_closed);
        }
        self.sync_sidebar_rail(Instant::now(), cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn handle_reconnect_device(&mut self, cx: &mut Context<Self>) {
        self.state.recovery.full_page = None;
        let pos = self.effective_seek_base_ms();
        let dur_ms = self.active_duration_ms();
        let _ = self.host.stop();
        self.host.set_stopped_clock(dur_ms, pos);
        self.state.playback.engine_has_track = false;
        self.state.playback.loading_track_key = None;
        self.state.playback.pending_toggle = None;
        self.state.playback.pending_seek = None;
        self.state.playback.playback_state = PlaybackState::Stopped;
        self.state.playback.pending_resume_ms = (pos > 0).then_some(pos);
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));

        let saved_profile = self.state.connection.connected_server.clone().or_else(|| {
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
                        .cloned()
                })
        });
        let auth_mode = saved_profile
            .as_ref()
            .map_or(AuthMode::ApiKey, |s| s.auth_mode);
        if let Some(profile) = saved_profile {
            self.server_url_input
                .update(cx, |input, cx| input.set_value(profile.base_url, cx));
        }
        self.state.connection.onboarding_auth_mode = auth_mode;
        let (placeholder, masked, prompt_label) = match auth_mode {
            AuthMode::ApiKey => ("Device key (tbk_...)", true, "device key"),
            AuthMode::Bearer => ("Bearer access token", true, "bearer token"),
            AuthMode::Forwarded => (
                "Forwarded session (no key needed)",
                false,
                "forwarded session",
            ),
        };
        self.credential_input.update(cx, |input, cx| {
            input.set_value("", cx);
            input.configure(placeholder, masked, cx);
        });
        self.state.connection.connected_server = None;
        self.state.needs_root_focus = true;
        self.state.connection.onboarding_status = Some(format!(
            "Your playback queue and position are preserved. Enter your {prompt_label} to reconnect."
        ));
        self.sync_leaf_views(cx);
        cx.notify();
    }
}
