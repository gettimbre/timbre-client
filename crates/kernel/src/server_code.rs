//! Timbre server failure codes the client acts on, and the one mapping from an
//! HTTP status plus server code to a [`ServerFailure`] class.
//!
//! Every client decision about a server code goes through
//! [`ServerFailure::classify`], so a new server code is wired in one place.

use crate::failure::RecoveryKind;

/// `/api/v1` rejected the device credential.
pub const API_UNAUTHORIZED: &str = "api.unauthorized";
/// `/api/v1` credential conflicts with another auth mode.
pub const API_AUTH_CONFLICT: &str = "api.auth_conflict";
/// `/api/v1` does not support the offered auth mode.
pub const API_AUTH_UNSUPPORTED: &str = "api.auth_unsupported";
/// An optional server module is not mounted (`501`).
pub const API_UNAVAILABLE: &str = "api.unavailable";
/// Server library root is unreadable.
pub const LIBRARY_ROOT_INVALID: &str = "library.root_invalid";
/// Playlist changed on another device.
pub const PLAYLISTS_CONFLICT: &str = "playlists.conflict";
/// Playlist is owned by a federated source.
pub const PLAYLISTS_FEDERATED: &str = "playlists.federated";
/// Track needs client-side DRM playback.
pub const STREAM_CLIENT_DRM: &str = "stream.client_drm";
/// Provider account must be linked again.
pub const PROVIDERS_RELINK_REQUIRED: &str = "providers.relink_required";
/// Provider will not stream this item for the account.
pub const PROVIDERS_TRACK_UNAVAILABLE: &str = "providers.track_unavailable";
/// Provider lacks the requested capability (`501`).
pub const PROVIDERS_NOT_SUPPORTED: &str = "providers.not_supported";
/// Setup request refused by the provider.
pub const PROVIDERS_FORBIDDEN: &str = "providers.forbidden";
/// Setup request was malformed.
pub const PROVIDERS_BAD_REQUEST: &str = "providers.bad_request";
/// Credential vault key is missing (`503` from a server that is up).
pub const PROVIDERS_VAULT_UNAVAILABLE: &str = "providers.vault_unavailable";
/// Provider is not running.
pub const PROVIDERS_UNAVAILABLE: &str = "providers.unavailable";
/// Provider upstream failed.
pub const PROVIDERS_UPSTREAM_ERROR: &str = "providers.upstream_error";
/// Provider is at capacity.
pub const PROVIDERS_BUSY: &str = "providers.busy";
/// Plugin upstream answered 401 (`409`).
pub const PLUGIN_RELINK_REQUIRED: &str = "plugin.relink_required";
/// Plugin reported the item missing (`404`).
pub const PLUGIN_NOT_FOUND: &str = "plugin.not_found";
/// Plugin did not answer in time.
pub const PLUGIN_TIMEOUT: &str = "plugin.timeout";
/// Device-flow link still waiting for the user (`409`).
pub const PLUGIN_AUTH_PENDING: &str = "plugin.auth_pending";
/// Device-flow link polled too fast (`409`).
pub const PLUGIN_AUTH_SLOW_DOWN: &str = "plugin.auth_slow_down";

const PLUGIN_PREFIX: &str = "plugin.";
const PROVIDERS_PREFIX: &str = "providers.";
const FETCH_PREFIX: &str = "fetch.";

/// What a non-2xx server answer means to the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerFailure {
    /// External provider account needs linking again.
    ProviderRelink,
    /// Track requires client-side DRM.
    ClientDrm,
    /// Provider refuses this item for the account.
    TrackUnavailable,
    /// Provider lacks the feature.
    NotSupported,
    /// Optimistic concurrency conflict.
    Conflict,
    /// Setup refusal or vault problem shown inline in the wizard.
    SetupRefused,
    /// Plugin timed out.
    SourceTimeout,
    /// Provider is busy.
    SourceBusy,
    /// Plugin or provider failed behind a healthy server.
    SourceFailed,
    /// Plugin reported the item missing.
    SourceNotFound,
    /// Server could not fetch upstream media.
    UpstreamFetch,
    /// Optional server module is not mounted.
    FeatureUnavailable,
    /// Timbre credential rejected.
    AuthRevoked,
    /// Library root unreadable.
    LibraryPermission,
    /// Server itself is down or overloaded.
    ServerUnavailable,
    /// Plain `404` from the server.
    NotFound,
    /// Any other refusal.
    Rejected,
}

impl ServerFailure {
    /// Classify by server code alone; `None` when the client has no rule for it.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        let class = match code {
            PROVIDERS_RELINK_REQUIRED | PLUGIN_RELINK_REQUIRED => Self::ProviderRelink,
            STREAM_CLIENT_DRM => Self::ClientDrm,
            PROVIDERS_TRACK_UNAVAILABLE => Self::TrackUnavailable,
            PROVIDERS_NOT_SUPPORTED => Self::NotSupported,
            PLAYLISTS_CONFLICT | PLAYLISTS_FEDERATED => Self::Conflict,
            PROVIDERS_FORBIDDEN | PROVIDERS_BAD_REQUEST | PROVIDERS_VAULT_UNAVAILABLE => {
                Self::SetupRefused
            }
            PLUGIN_TIMEOUT => Self::SourceTimeout,
            PROVIDERS_BUSY => Self::SourceBusy,
            PLUGIN_NOT_FOUND => Self::SourceNotFound,
            PROVIDERS_UNAVAILABLE | PROVIDERS_UPSTREAM_ERROR => Self::SourceFailed,
            API_UNAVAILABLE => Self::FeatureUnavailable,
            API_UNAUTHORIZED | API_AUTH_CONFLICT | API_AUTH_UNSUPPORTED => Self::AuthRevoked,
            LIBRARY_ROOT_INVALID => Self::LibraryPermission,
            _ if code.starts_with(PLUGIN_PREFIX) => Self::SourceFailed,
            _ if code.starts_with(FETCH_PREFIX) => Self::UpstreamFetch,
            _ => return None,
        };
        Some(class)
    }

    /// Classify a non-2xx answer. A known server code wins over the status, so
    /// a `5xx` from a plugin behind a healthy server never reads as an outage.
    #[must_use]
    pub fn classify(status: u16, code: Option<&str>) -> Self {
        if let Some(class) = code.and_then(Self::from_code) {
            return class;
        }
        match status {
            401 => Self::AuthRevoked,
            404 => Self::NotFound,
            408 | 429 | 500..=599 => Self::ServerUnavailable,
            _ => Self::Rejected,
        }
    }

    /// Classify a non-2xx answer, elevating provider/plugin errors carrying an
    /// `auth_expired` or `relink_required` reason into [`Self::ProviderRelink`].
    #[must_use]
    pub fn classify_with_reason(status: u16, code: Option<&str>, reason: Option<&str>) -> Self {
        if let (Some(c), Some(r)) = (code, reason)
            && (c.starts_with(PLUGIN_PREFIX) || c.starts_with(PROVIDERS_PREFIX))
            && matches!(r, "auth_expired" | "relink_required")
        {
            return Self::ProviderRelink;
        }
        Self::classify(status, code)
    }

    /// Recovery surface this class drives.
    #[must_use]
    pub fn recovery(self) -> RecoveryKind {
        match self {
            Self::ProviderRelink => RecoveryKind::ProviderAuthRequired,
            Self::ClientDrm => RecoveryKind::ClientDrm,
            Self::TrackUnavailable => RecoveryKind::TrackUnavailable,
            Self::Conflict => RecoveryKind::Conflict,
            Self::SourceNotFound | Self::NotFound => RecoveryKind::NotFound,
            Self::AuthRevoked => RecoveryKind::AuthRevoked,
            Self::LibraryPermission => RecoveryKind::LibraryPermission,
            Self::ServerUnavailable => RecoveryKind::ServerUnreachable,
            Self::NotSupported
            | Self::SetupRefused
            | Self::SourceTimeout
            | Self::SourceBusy
            | Self::SourceFailed
            | Self::UpstreamFetch
            | Self::FeatureUnavailable
            | Self::Rejected => RecoveryKind::Internal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_override_the_status() {
        for (status, code, want) in [
            (
                409,
                PLUGIN_RELINK_REQUIRED,
                RecoveryKind::ProviderAuthRequired,
            ),
            (
                401,
                PROVIDERS_RELINK_REQUIRED,
                RecoveryKind::ProviderAuthRequired,
            ),
            (
                409,
                PROVIDERS_RELINK_REQUIRED,
                RecoveryKind::ProviderAuthRequired,
            ),
            (404, PLUGIN_NOT_FOUND, RecoveryKind::NotFound),
            (503, PROVIDERS_VAULT_UNAVAILABLE, RecoveryKind::Internal),
            (501, API_UNAVAILABLE, RecoveryKind::Internal),
            (504, "fetch.timeout", RecoveryKind::Internal),
            (502, "fetch.upstream_error", RecoveryKind::Internal),
            (503, "plugin.unavailable", RecoveryKind::Internal),
            (503, LIBRARY_ROOT_INVALID, RecoveryKind::LibraryPermission),
        ] {
            assert_eq!(
                ServerFailure::classify(status, Some(code)).recovery(),
                want,
                "{status} {code}"
            );
        }
    }

    #[test]
    fn unknown_codes_fall_back_to_status() {
        assert_eq!(
            ServerFailure::classify(503, Some("auth.not_configured")),
            ServerFailure::ServerUnavailable
        );
        assert_eq!(
            ServerFailure::classify(401, None),
            ServerFailure::AuthRevoked
        );
        assert_eq!(ServerFailure::classify(404, None), ServerFailure::NotFound);
        assert_eq!(
            ServerFailure::classify(409, Some("library.scan_running")),
            ServerFailure::Rejected
        );
        assert_eq!(ServerFailure::from_code("library.scan_running"), None);
    }

    #[test]
    fn auth_expired_reason_elevates_provider_error_to_relink() {
        assert_eq!(
            ServerFailure::classify_with_reason(
                502,
                Some("plugin.rpc_error"),
                Some("auth_expired")
            ),
            ServerFailure::ProviderRelink
        );
        assert_eq!(
            ServerFailure::classify_with_reason(
                503,
                Some(PROVIDERS_UNAVAILABLE),
                Some("ip_blocked")
            ),
            ServerFailure::SourceFailed
        );
    }
}
