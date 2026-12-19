//! Standalone local sidecar server bootstrap, loopback proxy bypass, and
//! non-destructive local-mode disconnect for `DesktopHost`.

use crate::events::log_events;
use crate::host::DesktopHost;
use std::sync::PoisonError;
use timbre_client_kernel::{
    AuthCredential, AuthMode, CredentialStore, Fallible, Level, LogValue, RecoveryKind, ServerId,
};
use timbre_edge_local_server::{LOCAL_SERVER_ID, LOCAL_SERVER_NAME};
use timbre_ui_gpui::host::{ConnectParams, ConnectedSession};

/// Return `true` when `base_url` targets a local loopback host (`127.0.0.1`,
/// `localhost`, or `[::1]`) so environment proxies never hijack local traffic.
pub(crate) fn is_loopback_url(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if host_port.starts_with("[::1]") {
        return true;
    }
    let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

impl DesktopHost {
    pub(crate) fn connect_local_impl(&self) -> Fallible<ConnectedSession> {
        let local_id = ServerId::new(LOCAL_SERVER_ID).map_err(|err| {
            Box::new(timbre_client_kernel::ClientFailure::new(
                timbre_edge_local_server::failures::CONFIG_FAILED,
                RecoveryKind::Internal,
                err.to_string(),
            ))
        })?;
        let existing_key = self.keychain.load(&local_id).ok().flatten();
        let session = self.local_server.ensure_running(existing_key)?;

        let params = ConnectParams {
            server_id: Some(local_id.clone()),
            name: Some(LOCAL_SERVER_NAME.to_owned()),
            base_url: session.base_url.clone(),
            auth_mode: AuthMode::ApiKey,
            credential: AuthCredential::ApiKey(session.api_key),
        };
        match self.connect_server_impl(params) {
            Ok(connected) => Ok(connected),
            Err(err) if err.recovery == RecoveryKind::AuthRevoked && !session.freshly_issued => {
                // Recover automatically when the local database was reset while
                // an older device key remained in the OS keychain.
                let fresh_key = self.local_server.reissue_credential()?;
                self.connect_server_impl(ConnectParams {
                    server_id: Some(local_id),
                    name: Some(LOCAL_SERVER_NAME.to_owned()),
                    base_url: session.base_url,
                    auth_mode: AuthMode::ApiKey,
                    credential: AuthCredential::ApiKey(fresh_key),
                })
            }
            Err(err) => Err(err),
        }
    }

    /// Disconnect from the managed local sidecar and stop it cleanly WITHOUT
    /// revoking its device key or deleting local server data, so the user can
    /// switch between remote and local mode at any time.
    pub(crate) fn disconnect_local_impl(&self, server_id: &ServerId) {
        let _ = self.stop_playback_and_invalidate();
        {
            let mut guard = self.session.write().unwrap_or_else(PoisonError::into_inner);
            if guard
                .as_ref()
                .is_some_and(|active| active.server.server_id == *server_id)
            {
                let _ = guard.take();
            }
        }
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
        self.local_server.stop();
        self.logger.emit(
            Level::Info,
            log_events::SERVER_LOGOUT,
            &[("server", server_id.as_str().log_value())],
        );
    }
}

pub(crate) fn default_server_label(base_url: &str) -> String {
    let trimmed = base_url
        .trim()
        .strip_prefix("https://")
        .or_else(|| base_url.trim().strip_prefix("http://"))
        .unwrap_or(base_url.trim());
    let host = trimmed.split('/').next().unwrap_or("Timbre");
    if host.is_empty() {
        "Timbre".to_owned()
    } else {
        host.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::is_loopback_url;

    #[test]
    fn detects_loopback_urls_and_rejects_remote_hosts() {
        for local in [
            "http://127.0.0.1:41234",
            "https://127.0.0.1:4533/api",
            "http://localhost:4533",
            "http://LOCALHOST",
            "http://[::1]:4533",
        ] {
            assert!(is_loopback_url(local), "{local} should be loopback");
        }
        for remote in [
            "https://timbre.lunateque.com",
            "http://192.168.1.50:4533",
            "http://127.0.0.2:4533",
            "https://localhost.example.com",
        ] {
            assert!(!is_loopback_url(remote), "{remote} should not be loopback");
        }
    }

    #[test]
    #[ignore = "requires TIMBRE_LOCAL_SERVER_BIN pointing at a built timbre server binary"]
    fn live_local_sidecar_bootstraps_connects_disconnects_and_reconnects() {
        use crate::host::DesktopHost;
        use std::sync::Arc;
        use timbre_client_kernel::{NoopLogger, ServerId};
        use timbre_edge_local_server::{LOCAL_SERVER_ID, LOCAL_USER};

        assert!(
            std::env::var_os(timbre_edge_local_server::SERVER_BIN_ENV).is_some(),
            "set TIMBRE_LOCAL_SERVER_BIN to run this live sidecar test"
        );
        let dir = std::env::temp_dir().join(format!("timbre_live_local_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let host = DesktopHost::new(
            &dir,
            Arc::new(crate::logger::LogContext::new(&dir)),
            Arc::new(NoopLogger),
            Arc::new(std::sync::Mutex::new(None)),
        )
        .expect("init desktop host");
        let first = host
            .connect_local_impl()
            .expect("first local connect succeeds");
        assert_eq!(first.server.server_id.as_str(), LOCAL_SERVER_ID);
        assert!(first.server.base_url.starts_with("http://127.0.0.1:"));
        assert_eq!(
            first.auth_me.as_ref().map(|m| m.user.as_str()),
            Some(LOCAL_USER)
        );
        assert!(!first.offline);

        // Disconnecting local mode stops the sidecar cleanly without destroying local state.
        let local_id = ServerId::new(LOCAL_SERVER_ID).expect("local server id");
        host.logout_impl(&local_id).expect("disconnect local");

        // Reconnecting via saved server reboots the sidecar on a fresh ephemeral port.
        let second = host
            .connect_saved_server_impl(&local_id)
            .expect("reconnect saved local succeeds");
        assert_eq!(second.server.server_id.as_str(), LOCAL_SERVER_ID);
        assert!(second.server.base_url.starts_with("http://127.0.0.1:"));
        assert_eq!(
            second.auth_me.as_ref().map(|m| m.user.as_str()),
            Some(LOCAL_USER)
        );

        host.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
