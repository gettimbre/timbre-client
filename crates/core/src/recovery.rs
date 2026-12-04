//! Typed failure-to-recovery routing for all six Round 5 client surfaces.

use timbre_client_kernel::{ClientFailure, RecoveryKind, SphereMode};

/// Concrete actionable button rendered on a recovery surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    /// Retry server connection (morphs sphere to `Syncing`).
    RetryConnection,
    /// Continue playback from downloaded local cache.
    PlayOffline {
        /// Number of downloaded tracks ready offline.
        downloaded_tracks: usize,
    },
    /// Open server switcher.
    SwitchServer,
    /// Re-authenticate this device while preserving queue and playhead.
    ReconnectDevice,
    /// Sign in with a different account.
    SwitchAccount,
    /// Trigger server library scan (morphs sphere to `Scanning`).
    ScanLibrary,
    /// Navigate back to Albums.
    BackToAlbums,
    /// Clear the active search query.
    ClearSearch,
    /// Attempt lossless direct-play restoration.
    RetryLossless,
    /// Dismiss a non-blocking toast.
    Dismiss,
    /// Open skipped-directories diagnostics list.
    InspectSkipped,
    /// Retry library scan after fixing filesystem permissions.
    RetryScan,
    /// Pin and trust the displayed SHA-256 certificate fingerprint.
    TrustServer,
    /// Abort connecting to the untrusted server.
    Cancel,
}

/// Full-page recovery state (offline, revoked device, or 404/empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullPageRecovery {
    /// Sphere animation state displayed naked above copy.
    pub sphere_mode: SphereMode,
    /// Human-readable headline.
    pub title: String,
    /// Calm explanatory body.
    pub message: String,
    /// Whether the active playback queue and playhead remain preserved.
    pub preserve_queue_and_playhead: bool,
    /// Ordered actionable buttons.
    pub actions: Vec<RecoveryAction>,
}

/// Non-blocking floating toast recovery state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastRecovery {
    /// Sphere animation state inside the toast.
    pub sphere_mode: SphereMode,
    /// Primary toast line.
    pub title: String,
    /// Secondary detail line.
    pub detail: String,
    /// Action buttons.
    pub actions: Vec<RecoveryAction>,
}

/// Inline recovery banner (for example inside Folders).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerRecovery {
    /// Sphere animation state.
    pub sphere_mode: SphereMode,
    /// Banner message.
    pub message: String,
    /// Action buttons.
    pub actions: Vec<RecoveryAction>,
}

/// Focused TLS certificate trust / rotation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsDialogRecovery {
    /// Sphere animation state (`Locked`).
    pub sphere_mode: SphereMode,
    /// Dialog headline.
    pub title: String,
    /// Explanation noting whether this is first connect or a cert rotation.
    pub message: String,
    /// Formatted SHA-256 certificate fingerprint.
    pub fingerprint_sha256: String,
    /// `true` when an existing pinned certificate changed.
    pub is_rotation: bool,
    /// Action buttons (`TrustServer`, `Cancel`).
    pub actions: Vec<RecoveryAction>,
}

/// One of the four Round 5 recovery presentations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoverySurface {
    /// Full-page recovery screen.
    FullPage(FullPageRecovery),
    /// Floating non-blocking toast bar.
    Toast(ToastRecovery),
    /// Inline warning banner.
    Banner(BannerRecovery),
    /// Focused TLS certificate verification dialog.
    TlsDialog(TlsDialogRecovery),
}

/// Context provided when routing a failure into a UI recovery surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveryContext {
    /// Downloaded tracks available for offline playback.
    pub downloaded_tracks: usize,
    /// `true` when the failure occurred inside the dedicated Search view.
    pub in_search: bool,
    /// SHA-256 fingerprint reported by a TLS verification failure.
    pub tls_fingerprint: Option<String>,
    /// `true` when a previously trusted server changed its certificate.
    pub tls_cert_rotated: bool,
}

/// Pure router mapping typed failures and HTTP responses to Round 5 surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecoveryRouter;

impl RecoveryRouter {
    /// Classify an HTTP status and optional Timbre server failure code.
    ///
    /// Guarantees `5xx` (including `503`) NEVER maps to [`RecoveryKind::NotFound`].
    pub fn classify_http(status: u16, server_code: Option<&str>) -> RecoveryKind {
        if let Some(code) = server_code {
            if code.starts_with("auth.") || code == "api.unauthorized" {
                return RecoveryKind::AuthRevoked;
            }
            if code == "playlists.conflict" {
                return RecoveryKind::Conflict;
            }
            if code == "folders.permission_denied" || code == "library.permission_denied" {
                return RecoveryKind::LibraryPermission;
            }
        }
        match status {
            401 => RecoveryKind::AuthRevoked,
            404 => RecoveryKind::NotFound,
            409 => RecoveryKind::Conflict,
            408 | 429 | 500..=599 => RecoveryKind::ServerUnreachable,
            _ => RecoveryKind::Internal,
        }
    }

    /// Route a [`ClientFailure`] into its Round 5 recovery surface.
    pub fn route(failure: &ClientFailure, ctx: &RecoveryContext) -> RecoverySurface {
        let effective_kind = match failure.http_status {
            // Never let a 5xx server failure masquerade as a 404 not-found page.
            Some(500..=599) => RecoveryKind::ServerUnreachable,
            Some(401) => RecoveryKind::AuthRevoked,
            _ => failure.recovery,
        };

        match effective_kind {
            RecoveryKind::ServerUnreachable | RecoveryKind::Offline => {
                let mut actions = vec![RecoveryAction::RetryConnection];
                if ctx.downloaded_tracks > 0 {
                    actions.push(RecoveryAction::PlayOffline {
                        downloaded_tracks: ctx.downloaded_tracks,
                    });
                }
                actions.push(RecoveryAction::SwitchServer);
                RecoverySurface::FullPage(FullPageRecovery {
                    sphere_mode: SphereMode::Offline,
                    title: "Server unreachable".to_owned(),
                    message: failure.public_message.clone(),
                    preserve_queue_and_playhead: true,
                    actions,
                })
            }
            RecoveryKind::AuthRevoked => RecoverySurface::FullPage(FullPageRecovery {
                sphere_mode: SphereMode::Locked,
                title: "Device signed out".to_owned(),
                message: "Your playback queue and position are preserved. Reconnect this device to resume streaming.".to_owned(),
                preserve_queue_and_playhead: true,
                actions: vec![
                    RecoveryAction::ReconnectDevice,
                    RecoveryAction::SwitchAccount,
                ],
            }),
            RecoveryKind::NotFound => RecoverySurface::FullPage(FullPageRecovery {
                sphere_mode: SphereMode::Drifting,
                title: if ctx.in_search {
                    "Nothing matched your search".to_owned()
                } else {
                    "Nothing here".to_owned()
                },
                message: failure.public_message.clone(),
                preserve_queue_and_playhead: true,
                actions: if ctx.in_search {
                    vec![RecoveryAction::ClearSearch, RecoveryAction::ScanLibrary]
                } else {
                    vec![RecoveryAction::ScanLibrary, RecoveryAction::BackToAlbums]
                },
            }),
            RecoveryKind::StreamFallback => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Transcoding,
                title: "Connection dipped - switched to Opus 160".to_owned(),
                detail: "Playback continued without interruption.".to_owned(),
                actions: vec![RecoveryAction::RetryLossless, RecoveryAction::Dismiss],
            }),
            RecoveryKind::LibraryPermission => RecoverySurface::Banner(BannerRecovery {
                sphere_mode: SphereMode::Scanning,
                message: failure.public_message.clone(),
                actions: vec![RecoveryAction::InspectSkipped, RecoveryAction::RetryScan],
            }),
            RecoveryKind::TlsPinMismatch => RecoverySurface::TlsDialog(TlsDialogRecovery {
                sphere_mode: SphereMode::Locked,
                title: if ctx.tls_cert_rotated {
                    "Server certificate changed".to_owned()
                } else {
                    "Trust local server certificate".to_owned()
                },
                message: failure.public_message.clone(),
                fingerprint_sha256: ctx
                    .tls_fingerprint
                    .clone()
                    .unwrap_or_else(|| "unavailable".to_owned()),
                is_rotation: ctx.tls_cert_rotated,
                actions: vec![RecoveryAction::TrustServer, RecoveryAction::Cancel],
            }),
            RecoveryKind::Conflict => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Syncing,
                title: "Playlist changed on another device".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::RetryConnection, RecoveryAction::Dismiss],
            }),
            RecoveryKind::Internal => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Drifting,
                title: "Action could not complete".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::Dismiss],
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_kernel::failure::codes;

    #[test]
    fn maps_all_six_round5_surfaces_and_never_turns_5xx_into_not_found() {
        assert_eq!(
            RecoveryRouter::classify_http(503, None),
            RecoveryKind::ServerUnreachable
        );
        assert_eq!(
            RecoveryRouter::classify_http(500, None),
            RecoveryKind::ServerUnreachable
        );
        assert_eq!(
            RecoveryRouter::classify_http(404, None),
            RecoveryKind::NotFound
        );

        let err_503 = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::NotFound,
            "Service temporarily overloaded",
        )
        .with_http_status(503);
        let surface = RecoveryRouter::route(
            &err_503,
            &RecoveryContext {
                downloaded_tracks: 24,
                ..RecoveryContext::default()
            },
        );
        match surface {
            RecoverySurface::FullPage(page) => {
                assert_eq!(page.sphere_mode, SphereMode::Offline);
                assert!(page.actions.contains(&RecoveryAction::PlayOffline {
                    downloaded_tracks: 24
                }));
            }
            other => panic!("expected FullPage offline, got {other:?}"),
        }

        let auth_err = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::AuthRevoked,
            "Device revoked",
        )
        .with_http_status(401);
        match RecoveryRouter::route(&auth_err, &RecoveryContext::default()) {
            RecoverySurface::FullPage(page) => {
                assert_eq!(page.sphere_mode, SphereMode::Locked);
                assert!(page.preserve_queue_and_playhead);
                assert!(page.actions.contains(&RecoveryAction::ReconnectDevice));
            }
            other => panic!("expected FullPage locked, got {other:?}"),
        }

        let fallback = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::StreamFallback,
            "Switched to Opus 160",
        );
        match RecoveryRouter::route(&fallback, &RecoveryContext::default()) {
            RecoverySurface::Toast(toast) => {
                assert_eq!(toast.sphere_mode, SphereMode::Transcoding);
                assert!(toast.actions.contains(&RecoveryAction::RetryLossless));
            }
            other => panic!("expected Toast fallback, got {other:?}"),
        }

        let perm = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::LibraryPermission,
            "2 folders skipped",
        );
        assert!(matches!(
            RecoveryRouter::route(&perm, &RecoveryContext::default()),
            RecoverySurface::Banner(b) if b.sphere_mode == SphereMode::Scanning
        ));

        let tls = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::TlsPinMismatch,
            "Verify LAN server fingerprint",
        );
        match RecoveryRouter::route(
            &tls,
            &RecoveryContext {
                tls_fingerprint: Some("AA:BB:CC".to_owned()),
                tls_cert_rotated: true,
                ..RecoveryContext::default()
            },
        ) {
            RecoverySurface::TlsDialog(dialog) => {
                assert_eq!(dialog.sphere_mode, SphereMode::Locked);
                assert_eq!(dialog.fingerprint_sha256, "AA:BB:CC");
                assert!(dialog.is_rotation);
            }
            other => panic!("expected TlsDialog, got {other:?}"),
        }

        let missing = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::NotFound,
            "Album moved",
        )
        .with_http_status(404);
        assert!(matches!(
            RecoveryRouter::route(&missing, &RecoveryContext::default()),
            RecoverySurface::FullPage(p) if p.sphere_mode == SphereMode::Drifting
        ));
    }
}
