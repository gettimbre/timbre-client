//! Typed failure-to-recovery routing for all client recovery surfaces.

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
    /// Navigate to Sources to reconnect an external provider account.
    OpenSources,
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

/// One of the four client recovery presentations.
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

/// Pure router mapping typed failures and HTTP responses to recovery surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecoveryRouter;

impl RecoveryRouter {
    /// Classify an HTTP status and optional Timbre server failure code.
    ///
    /// Guarantees `5xx` (including `503`), `408`, and `429` NEVER map to
    /// [`RecoveryKind::NotFound`], and only real `/api/v1` authentication
    /// rejection codes map to [`RecoveryKind::AuthRevoked`].
    pub fn classify_http(status: u16, server_code: Option<&str>) -> RecoveryKind {
        if let Some(code) = server_code {
            if code == "providers.relink_required" {
                return RecoveryKind::ProviderAuthRequired;
            }
            if code == "stream.client_drm" {
                return RecoveryKind::ClientDrm;
            }
            if code == "providers.track_unavailable" {
                return RecoveryKind::TrackUnavailable;
            }
            if matches!(
                code,
                "api.unauthorized" | "api.auth_conflict" | "api.auth_unsupported"
            ) {
                return RecoveryKind::AuthRevoked;
            }
            if matches!(code, "playlists.conflict" | "playlists.federated") {
                return RecoveryKind::Conflict;
            }
            if code == "library.root_invalid" {
                return RecoveryKind::LibraryPermission;
            }
            if code == PROVIDER_NOT_SUPPORTED || source_failure_title(code).is_some() {
                return RecoveryKind::Internal;
            }
        }
        match status {
            401 => RecoveryKind::AuthRevoked,
            404 => RecoveryKind::NotFound,
            408 | 429 | 500..=599 => RecoveryKind::ServerUnreachable,
            _ => RecoveryKind::Internal,
        }
    }

    /// Build an inline library permission banner when a library scan reports
    /// unreadable files or folders (`ScanStatusWire.unreadable > 0`).
    pub fn scan_unreadable_banner(unreadable_count: u64) -> Option<BannerRecovery> {
        if unreadable_count == 0 {
            return None;
        }
        let noun = if unreadable_count == 1 {
            "item"
        } else {
            "items"
        };
        Some(BannerRecovery {
            sphere_mode: SphereMode::Scanning,
            message: format!(
                "Library scan skipped {unreadable_count} unreadable {noun}. Check server folder permissions."
            ),
            actions: vec![RecoveryAction::InspectSkipped, RecoveryAction::RetryScan],
        })
    }

    /// Route a [`ClientFailure`] into its recovery surface.
    pub fn route(failure: &ClientFailure, ctx: &RecoveryContext) -> RecoverySurface {
        match effective_recovery_kind(failure) {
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
            RecoveryKind::TlsPinMismatch => route_tls_dialog(failure, ctx),
            RecoveryKind::Conflict => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Syncing,
                title: "Playlist changed on another device".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::RetryConnection, RecoveryAction::Dismiss],
            }),
            RecoveryKind::ClientDrm => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Drifting,
                title: "DRM playback not supported".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::Dismiss],
            }),
            RecoveryKind::TrackUnavailable => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Drifting,
                title: "Track unavailable from its source".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::Dismiss],
            }),
            RecoveryKind::ProviderAuthRequired => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Locked,
                title: "Source account needs reconnect".to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::OpenSources, RecoveryAction::Dismiss],
            }),
            RecoveryKind::Internal => RecoverySurface::Toast(ToastRecovery {
                sphere_mode: SphereMode::Drifting,
                title: failure
                    .server_code
                    .as_deref()
                    .and_then(source_failure_title)
                    .unwrap_or("Action could not complete")
                    .to_owned(),
                detail: failure.public_message.clone(),
                actions: vec![RecoveryAction::Dismiss],
            }),
        }
    }
}

fn route_tls_dialog(failure: &ClientFailure, ctx: &RecoveryContext) -> RecoverySurface {
    let is_rotation = ctx.tls_cert_rotated
        || failure
            .tls_mismatch
            .as_ref()
            .is_some_and(|info| info.previous_sha256.is_some());
    let fingerprint_sha256 = ctx
        .tls_fingerprint
        .clone()
        .or_else(|| {
            failure
                .tls_mismatch
                .as_ref()
                .map(|info| info.observed_sha256.clone())
        })
        .unwrap_or_else(|| "unavailable".to_owned());
    RecoverySurface::TlsDialog(TlsDialogRecovery {
        sphere_mode: SphereMode::Locked,
        title: if is_rotation {
            "Server certificate changed".to_owned()
        } else {
            "Trust local server certificate".to_owned()
        },
        message: failure.public_message.clone(),
        fingerprint_sha256,
        is_rotation,
        actions: vec![RecoveryAction::TrustServer, RecoveryAction::Cancel],
    })
}

/// A provider answers `501` for a capability it lacks; that is not an outage.
const PROVIDER_NOT_SUPPORTED: &str = "providers.not_supported";

/// Toast title for a failure inside a provider plugin, or `None` for any other
/// server code. These arrive as `5xx` from a server that is up.
#[must_use]
pub fn source_failure_title(code: &str) -> Option<&'static str> {
    match code {
        "plugin.timeout" => Some("Source timed out"),
        "providers.busy" => Some("Source is busy"),
        "providers.unavailable" | "providers.upstream_error" => Some("Source failed"),
        _ if code.starts_with("plugin.") => Some("Source failed"),
        _ => None,
    }
}

fn effective_recovery_kind(failure: &ClientFailure) -> RecoveryKind {
    if let Some(code) = failure.server_code.as_deref()
        && (code == PROVIDER_NOT_SUPPORTED || source_failure_title(code).is_some())
    {
        return failure.recovery;
    }
    match failure.http_status {
        Some(401) if !matches!(failure.recovery, RecoveryKind::ProviderAuthRequired) => {
            RecoveryKind::AuthRevoked
        }
        // Preserve explicit library-permission, TLS, and stream-fallback classifications;
        // never let a transient 5xx/429/408 masquerade as 404.
        Some(408 | 429 | 500..=599)
            if !matches!(
                failure.recovery,
                RecoveryKind::LibraryPermission
                    | RecoveryKind::TlsPinMismatch
                    | RecoveryKind::StreamFallback
            ) =>
        {
            RecoveryKind::ServerUnreachable
        }
        _ => failure.recovery,
    }
}
