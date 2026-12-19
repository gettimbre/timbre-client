//! Server capability probe, TLS TOFU pin trust, authentication, and logout for `DesktopHost`.

use crate::events::{failures, log_events};
use crate::host::{ActiveServer, DesktopHost, now_ms};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_core::{SyncConfig, SyncCoordinator};
use timbre_client_kernel::{
    AuthCredential, AuthMode, Backend, CacheStore, Capabilities, CredentialStore, Fallible, Level,
    LogValue, ServerId,
};
use timbre_ui_gpui::host::{
    AppHost, ConnectParams, ConnectedSession, SavedServer, SyncSummary, derive_server_id,
};

impl DesktopHost {
    pub(crate) fn probe_server_impl(&self, base_url: &str) -> Fallible<Capabilities> {
        let server_id = derive_server_id(base_url);
        let backend = self.build_backend(&server_id, base_url, AuthCredential::None)?;
        backend.capabilities()
    }

    pub(crate) fn trust_tls_pin_impl(
        &self,
        server_id: &ServerId,
        host_port: &str,
        sha256_hex: &str,
    ) -> Fallible {
        self.storage
            .save_tofu_pin(server_id, host_port, sha256_hex, now_ms())?;
        let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(active) = guard.as_ref()
            && active.server.server_id == *server_id
            && let Some(backend) = &active.backend
        {
            backend.http().reset_connections();
        }
        Ok(())
    }

    pub(crate) fn connect_server_impl(&self, params: ConnectParams) -> Fallible<ConnectedSession> {
        let server_id = params
            .server_id
            .unwrap_or_else(|| derive_server_id(&params.base_url));
        let backend =
            self.build_backend(&server_id, &params.base_url, params.credential.clone())?;
        let auth_me = backend.auth_me()?;
        let caps = backend.capabilities().ok();
        let has_entities = caps
            .as_ref()
            .is_some_and(|c| c.modules.iter().any(|m| m == "entities"));
        let has_providers = caps
            .as_ref()
            .is_some_and(|c| c.modules.iter().any(|m| m == "providers"));

        let server = SavedServer {
            server_id: server_id.clone(),
            name: params
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| crate::host_local::default_server_label(&params.base_url)),
            base_url: params.base_url.trim().to_owned(),
            auth_mode: params.auth_mode,
            username: Some(auth_me.user.clone()),
        };

        // Run initial outbox flush and catalog sync BEFORE committing the server into
        // `self.session`, saved prefs, or OS keychain so a failed connect leaves no broken profile.
        let mut outbox = self.restore_outbox(&server_id)?;
        let initial_high_seq = outbox.next_seq().saturating_sub(1);
        self.flush_outbox_with(&server_id, backend.as_ref(), &mut outbox);
        let report = SyncCoordinator::new(SyncConfig {
            sync_entities: Some(has_entities),
            ..SyncConfig::default()
        })
        .sync_all(
            &server_id,
            backend.as_ref(),
            self.storage.as_ref(),
            self.logger.as_ref(),
        )?;

        let secret_to_store = match &params.credential {
            AuthCredential::ApiKey(secret) | AuthCredential::Bearer(secret) => Some(secret),
            AuthCredential::None => None,
        };
        if let Some(secret) = secret_to_store
            && let Err(err) = self.keychain.store(&server_id, secret)
        {
            self.logger.emit(
                Level::Warn,
                log_events::KEYCHAIN_WARNING,
                &[("detail", err.public_message.as_str().log_value())],
            );
            // Managed local mode can re-provision its key on next launch if no OS keychain runs.
            if server_id.as_str() != timbre_edge_local_server::LOCAL_SERVER_ID {
                return Err(err);
            }
        }

        let merged_new_ops = self.commit_active_server(
            server.clone(),
            Arc::clone(&backend),
            outbox,
            initial_high_seq,
            has_entities,
            has_providers,
        );
        if merged_new_ops > 0 {
            self.outbox_flusher.enqueue(server_id.clone());
        }
        self.upsert_saved_server(&server);

        let sync = Some(SyncSummary {
            catalog_pages: report.catalog_pages,
            playlist_pages: report.playlist_pages,
            activity_pages: report.activity_pages,
            tracks_pruned: report.tracks_pruned,
        });
        let offline_track_count = self.storage.offline_track_count(&server_id).unwrap_or(0);

        self.logger.emit(
            Level::Info,
            log_events::SERVER_CONNECTED,
            &[
                ("server", server_id.as_str().log_value()),
                ("offline", false.log_value()),
            ],
        );

        Ok(ConnectedSession {
            server,
            auth_me: Some(auth_me),
            offline: false,
            sync,
            offline_track_count,
        })
    }

    fn commit_active_server(
        &self,
        server: SavedServer,
        backend: Arc<timbre_backend_api::TimbreApiBackend>,
        mut outbox: timbre_client_core::OutboxQueue,
        initial_high_seq: u64,
        has_entities: bool,
        has_providers: bool,
    ) -> usize {
        let server_id = server.server_id.clone();
        let mut guard = self.session.write().unwrap_or_else(PoisonError::into_inner);
        let mut merged = 0usize;
        if let Some(prev) = guard.as_ref()
            && prev.server.server_id == server_id
        {
            let prev_pending = prev
                .outbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_ops();
            merged = outbox.merge_pending(&prev_pending, initial_high_seq);
            if merged > 0
                && let Err(err) = self.storage.save_outbox(&server_id, &outbox.snapshot())
            {
                self.logger.emit(
                    Level::Warn,
                    log_events::OUTBOX_SAVE_FAILED,
                    &[
                        ("server", server_id.as_str().log_value()),
                        ("code", err.code.as_str().log_value()),
                    ],
                );
            }
        }
        *guard = Some(ActiveServer {
            server,
            backend: Some(backend),
            outbox: Mutex::new(outbox),
            has_entities,
            has_providers,
        });
        merged
    }

    pub(crate) fn connect_saved_server_impl(
        &self,
        server_id: &ServerId,
    ) -> Fallible<ConnectedSession> {
        if server_id.as_str() == timbre_edge_local_server::LOCAL_SERVER_ID {
            return self.connect_local_impl();
        }
        let saved = self
            .saved_servers()
            .into_iter()
            .find(|s| s.server_id == *server_id)
            .ok_or_else(failures::server_not_found)?;
        let credential = match saved.auth_mode {
            AuthMode::Forwarded => AuthCredential::None,
            AuthMode::ApiKey => {
                let secret = self
                    .keychain
                    .load(server_id)?
                    .ok_or_else(failures::missing_credential)?;
                AuthCredential::ApiKey(secret)
            }
            AuthMode::Bearer => {
                let secret = self
                    .keychain
                    .load(server_id)?
                    .ok_or_else(failures::missing_credential)?;
                AuthCredential::Bearer(secret)
            }
        };
        self.connect_server_impl(ConnectParams {
            server_id: Some(saved.server_id),
            name: Some(saved.name),
            base_url: saved.base_url,
            auth_mode: saved.auth_mode,
            credential,
        })
    }

    pub(crate) fn connect_offline_impl(&self, server_id: &ServerId) -> Fallible<ConnectedSession> {
        let saved = self
            .saved_servers()
            .into_iter()
            .find(|s| s.server_id == *server_id)
            .ok_or_else(failures::server_not_found)?;
        let outbox = self.restore_outbox(server_id)?;
        {
            let mut guard = self.session.write().unwrap_or_else(PoisonError::into_inner);
            *guard = Some(ActiveServer {
                server: saved.clone(),
                backend: None,
                outbox: Mutex::new(outbox),
                has_entities: false,
                has_providers: false,
            });
        }
        let offline_track_count = self.storage.offline_track_count(server_id).unwrap_or(0);
        self.logger.emit(
            Level::Info,
            log_events::SERVER_CONNECTED,
            &[
                ("server", server_id.as_str().log_value()),
                ("offline", true.log_value()),
            ],
        );
        Ok(ConnectedSession {
            server: saved,
            auth_me: None,
            offline: true,
            sync: None,
            offline_track_count,
        })
    }

    pub(crate) fn logout_impl(&self, server_id: &ServerId) -> Fallible {
        if server_id.as_str() == timbre_edge_local_server::LOCAL_SERVER_ID {
            self.disconnect_local_impl(server_id);
            return Ok(());
        }
        // Invalidate any in-flight track loads or seeks before clearing the session
        // so background stream tasks cannot resurrect audio after sign-out.
        let _ = self.stop_playback_and_invalidate();
        let detached_backend = {
            let mut guard = self.session.write().unwrap_or_else(PoisonError::into_inner);
            let matching = guard
                .as_ref()
                .is_some_and(|active| active.server.server_id == *server_id);
            if matching {
                guard.take().and_then(|active| active.backend)
            } else {
                None
            }
        };
        // Complete all local prefs and keychain cleanup synchronously BEFORE spawning
        // the remote HTTP revoke so an immediate re-login can never be clobbered.
        if let Ok(mut ui_prefs) = self.try_load_ui_prefs() {
            if ui_prefs.last_server_id.as_ref() == Some(server_id) {
                ui_prefs.last_server_id = None;
            }
            if ui_prefs.session.server_id.as_ref() == Some(server_id) {
                ui_prefs.session.server_id = None;
                ui_prefs.session.queue.clear();
                ui_prefs.session.current_index = None;
                ui_prefs.session.position_ms = 0;
            }
            self.save_ui_prefs_sync(&ui_prefs);
        }

        self.keychain.delete(server_id)?;
        if let Some(backend) = detached_backend {
            let logout_logger = Arc::clone(&self.logger);
            let _ = std::thread::Builder::new()
                .name("timbre-logout".to_owned())
                .spawn(move || {
                    if let Err(err) = backend.logout() {
                        logout_logger.emit(
                            Level::Warn,
                            log_events::REMOTE_OP_FAILED,
                            &[
                                ("op", "logout".log_value()),
                                ("code", err.code.as_str().log_value()),
                            ],
                        );
                    }
                });
        }
        self.logger.emit(
            Level::Info,
            log_events::SERVER_LOGOUT,
            &[("server", server_id.as_str().log_value())],
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use timbre_client_kernel::NoopLogger;

    #[test]
    fn failed_prefs_load_quarantines_corrupt_file_and_blocks_ui_overwrite() {
        let dir = std::env::temp_dir().join(format!("timbre_r2_prefs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let prefs_path = dir.join("client_prefs.json");
        let corrupt_payload = b"{not-valid-json-preserve-me";
        fs::write(&prefs_path, corrupt_payload).expect("seed corrupt prefs");

        let log_ctx = Arc::new(crate::logger::LogContext::new(&dir));
        let lock = Arc::new(std::sync::Mutex::new(None));
        let host = DesktopHost::new(&dir, log_ctx, Arc::new(NoopLogger), lock).expect("init host");
        // Corrupt file was quarantined under a timestamped backup and session saves are blocked.
        let backups: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("client_prefs.json.corrupt-")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(backups[0].path()).expect("bak"), corrupt_payload);

        // UI prefs saves (volume/theme/quit) after failed startup load must NOT write empty servers.
        let ui_prefs = AppHost::load_ui_prefs(&host);
        AppHost::save_ui_prefs(&host, &ui_prefs);
        AppHost::save_ui_prefs_sync(&host, &ui_prefs);
        host.shutdown();
        assert!(
            !prefs_path.exists(),
            "UI save calls must be skipped while prefs_unreadable is set"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn outage_unreachable_failures_defer_without_burning_attempts() {
        use crate::host_outbox::classify_delivery_result;
        use timbre_client_core::{DeliveryOutcome, OutboxQueue, OutboxTargetKind};
        use timbre_client_kernel::{ClientFailure, RecoveryKind};

        let classify = |rec: RecoveryKind, status: Option<u16>| {
            let mut e = ClientFailure::new(failures::NOT_CONNECTED, rec, "err");
            if let Some(s) = status {
                e = e.with_http_status(s);
            }
            classify_delivery_result(Err(Box::new(e)))
        };

        let mut outbox = OutboxQueue::new("desktop", 99);
        let seq = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
        for i in 0..20 {
            let status = (i % 2 == 1).then_some(503);
            let outcome = classify(RecoveryKind::ServerUnreachable, status);
            assert!(outbox.record_outcome(seq, outcome).is_none());
        }
        assert_eq!(outbox.pending_len(), 1);
        assert_eq!(outbox.dead_letters().len(), 0);
        assert_eq!(outbox.peek().unwrap().attempts, 0);
        assert!(matches!(
            classify(RecoveryKind::ServerUnreachable, Some(500)),
            DeliveryOutcome::Retryable { .. }
        ));
        assert!(matches!(
            classify(RecoveryKind::Internal, Some(400)),
            DeliveryOutcome::Rejected { .. }
        ));
        assert!(matches!(
            classify(RecoveryKind::ProviderAuthRequired, Some(401)),
            DeliveryOutcome::Rejected { .. }
        ));
    }
}
