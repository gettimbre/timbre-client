//! Failure routing into recovery surfaces, and the screen name of crash files.

use super::{AppViewState, PendingTlsPrompt, Route};
use crate::host::derive_server_id;
use timbre_client_core::{RecoveryContext, RecoveryRouter, RecoverySurface, ToastRecovery};
use timbre_client_kernel::{ClientFailure, TlsMismatch};

impl AppViewState {
    /// Name of the open screen for crash files and diagnostics.
    pub const fn screen_name(&self) -> &'static str {
        if self.connection.connected_server.is_none() {
            return "onboarding";
        }
        if self.settings_open {
            return "settings";
        }
        if self.expand_open {
            return "now_playing";
        }
        match self.route {
            Route::Home => "home",
            Route::Albums { detail: None } => "albums",
            Route::Albums { detail: Some(_) } => "album_detail",
            Route::Tracks => "tracks",
            Route::Artists => "artists",
            Route::Folders => "folders",
            Route::Favorites => "favorites",
            Route::Playlists => "playlists",
            Route::Sources => "sources",
            Route::Search => "search",
            Route::Remote(_) => "remote_page",
        }
    }

    /// Route a [`ClientFailure`] into the appropriate recovery surface
    /// (`full_page`, `toast`, `folder_banner`, or `tls_prompt`).
    pub fn apply_failure(&mut self, failure: &ClientFailure, fallback_url: &str) {
        let downloaded_tracks = if self.catalog.offline_track_ids.is_empty() {
            self.connection.recovery_offline_count
        } else {
            self.catalog.offline_track_ids.len()
        };
        let tls = failure.tls_mismatch.as_ref();
        let ctx = RecoveryContext {
            downloaded_tracks,
            in_search: self.route == Route::Search,
            tls_fingerprint: tls.map(|m| m.observed_sha256.clone()),
            tls_cert_rotated: tls.is_some_and(|m| m.previous_sha256.is_some()),
        };
        match RecoveryRouter::route(failure, &ctx) {
            RecoverySurface::FullPage(full) => {
                self.expand_open = false;
                self.expand_mounted = false;
                self.expand_bar_dark = false;
                self.expand_controls_dark = false;
                self.hero_flight = None;
                self.stage_motion.clear();
                self.search_motion.clear();
                self.settings_open = false;
                self.needs_root_focus = true;
                self.recovery.full_page = Some(full);
            }
            RecoverySurface::Toast(toast) => {
                self.show_toast(toast);
            }
            RecoverySurface::Banner(banner) => {
                if self.route != Route::Folders {
                    self.show_toast(ToastRecovery {
                        sphere_mode: banner.sphere_mode,
                        title: "Library scan issue".to_owned(),
                        detail: banner.message.clone(),
                        actions: banner.actions.clone(),
                    });
                }
                self.recovery.folder_banner = Some(banner);
            }
            RecoverySurface::TlsDialog(dialog) => {
                let server_id = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.connection.recovery_server_id.clone())
                    .unwrap_or_else(|| derive_server_id(fallback_url));
                let base_url = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map_or_else(|| fallback_url.to_owned(), |s| s.base_url.clone());
                let mismatch = failure.tls_mismatch.clone().unwrap_or(TlsMismatch {
                    host_port: base_url.clone(),
                    observed_sha256: dialog.fingerprint_sha256.clone(),
                    previous_sha256: None,
                });
                let retry_saved_server = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.connection.recovery_server_id.clone());
                self.needs_root_focus = true;
                self.recovery.tls_prompt = Some(PendingTlsPrompt {
                    server_id,
                    base_url,
                    mismatch,
                    dialog,
                    retry_connect: true,
                    retry_saved_server,
                });
            }
        }
    }
}
