//! Failure codes, log events, and HTTP error envelope classification for `timbre-backend-api`.

use serde::Deserialize;
use timbre_client_kernel::{ClientFailure, FailureCode, LogEvent, RecoveryKind};

/// Failure codes owned by `timbre-backend-api`.
pub mod failures {
    use super::FailureCode;

    /// Base server URL was invalid or unsupported.
    pub const INVALID_BASE_URL: FailureCode = FailureCode::new("timbre_api.invalid_base_url");
    /// Server rejected or revoked the authentication credential.
    pub const UNAUTHORIZED: FailureCode = FailureCode::new("timbre_api.unauthorized");
    /// Requested resource was not found on the server (`404`).
    pub const NOT_FOUND: FailureCode = FailureCode::new("timbre_api.not_found");
    /// Optimistic concurrency conflict (`409 playlists.conflict` or `409 playlists.federated`).
    pub const CONFLICT: FailureCode = FailureCode::new("timbre_api.conflict");
    /// Track requires client-side DRM playback (`409 stream.client_drm`).
    pub const CLIENT_DRM: FailureCode = FailureCode::new("timbre_api.client_drm");
    /// Provider refuses to stream the item for this account (`providers.track_unavailable`).
    pub const TRACK_UNAVAILABLE: FailureCode = FailureCode::new("timbre_api.track_unavailable");
    /// External provider account must be linked or re-linked (`401 providers.relink_required`).
    pub const PROVIDER_AUTH_REQUIRED: FailureCode =
        FailureCode::new("timbre_api.provider_auth_required");
    /// Server reported unreadable library root permissions.
    pub const LIBRARY_PERMISSION: FailureCode = FailureCode::new("timbre_api.library_permission");
    /// Server returned `408`, `429`, or `5xx`.
    pub const SERVER_UNAVAILABLE: FailureCode = FailureCode::new("timbre_api.server_unavailable");
    /// A provider plugin timed out, crashed, or its upstream failed; the Timbre
    /// server itself answered.
    pub const SOURCE_FAILED: FailureCode = FailureCode::new("timbre_api.source_failed");
    /// Server rejected the request with another `4xx` status.
    pub const REQUEST_REJECTED: FailureCode = FailureCode::new("timbre_api.request_rejected");
    /// Server response JSON, identifier, or header could not be parsed.
    pub const INVALID_RESPONSE: FailureCode = FailureCode::new("timbre_api.invalid_response");
}

/// Structured log events emitted by `timbre-backend-api`.
pub mod log_events {
    use super::LogEvent;

    /// A `/api/v1` request returned a non-2xx error envelope.
    pub const REQUEST_ERROR: LogEvent = LogEvent::new("timbre_api.request_error");
    /// Device logout completed against `/api/v1/auth/logout`.
    pub const LOGOUT_COMPLETED: LogEvent = LogEvent::new("timbre_api.logout_completed");
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    code: String,
    message: String,
}

/// Parse Timbre's `{ "error": { "code", "message" } }` envelope and HTTP status
/// into a classified [`ClientFailure`]. Never masks `5xx`/`429`/`408` as `404`.
pub(crate) fn classify_http_error(status: u16, body: &[u8]) -> Box<ClientFailure> {
    let parsed = serde_json::from_slice::<ErrorEnvelope>(body).ok();
    classify_error_code(
        status,
        parsed.as_ref().map(|e| e.error.code.as_str()),
        parsed.as_ref().map(|e| e.error.message.as_str()),
    )
}

/// Classify a failure from its status and server code alone, as carried by
/// `X-Timbre-Error-Code` on bodiless `HEAD` responses.
pub(crate) fn classify_error_code(
    status: u16,
    server_code: Option<&str>,
    server_msg: Option<&str>,
) -> Box<ClientFailure> {
    let (code, recovery, default_msg) = match (status, server_code) {
        // Check provider relink and client DRM codes BEFORE generic 401/4xx so
        // an unlinked external provider never signs the user out of Timbre.
        (_, Some("providers.relink_required")) => (
            failures::PROVIDER_AUTH_REQUIRED,
            RecoveryKind::ProviderAuthRequired,
            "Link or reconnect your external provider account to access this item.",
        ),
        (_, Some("stream.client_drm")) => (
            failures::CLIENT_DRM,
            RecoveryKind::ClientDrm,
            "This track requires client-side DRM playback and cannot be streamed here.",
        ),
        (_, Some("providers.track_unavailable")) => (
            failures::TRACK_UNAVAILABLE,
            RecoveryKind::TrackUnavailable,
            "This track cannot be played from its source with your account.",
        ),
        // 501 would otherwise read as an outage and take over the whole window.
        (_, Some("providers.not_supported")) => (
            failures::REQUEST_REJECTED,
            RecoveryKind::Internal,
            "This source does not support that feature.",
        ),
        (_, Some("playlists.conflict" | "playlists.federated")) => (
            failures::CONFLICT,
            RecoveryKind::Conflict,
            "Resource was modified on another device.",
        ),
        // Setup refusals stay inline in the wizard; a 503 from a lost vault key
        // must not read as a server outage.
        (
            _,
            Some("providers.forbidden" | "providers.bad_request" | "providers.vault_unavailable"),
        ) => (
            failures::REQUEST_REJECTED,
            RecoveryKind::Internal,
            "The source refused this setup request.",
        ),
        (_, Some("plugin.timeout")) => (
            failures::SOURCE_FAILED,
            RecoveryKind::Internal,
            "The source did not answer in time. Try again in a moment.",
        ),
        (_, Some(code)) if is_source_failure_code(code) => (
            failures::SOURCE_FAILED,
            RecoveryKind::Internal,
            "The source failed to answer this request.",
        ),
        (401, _) | (_, Some("api.unauthorized" | "api.auth_conflict" | "api.auth_unsupported")) => {
            (
                failures::UNAUTHORIZED,
                RecoveryKind::AuthRevoked,
                "Authentication failed or device key was revoked.",
            )
        }
        (_, Some("library.root_invalid")) => (
            failures::LIBRARY_PERMISSION,
            RecoveryKind::LibraryPermission,
            "Server library root permissions prevented reading media.",
        ),
        (408 | 429 | 500..=599, _) => (
            failures::SERVER_UNAVAILABLE,
            RecoveryKind::ServerUnreachable,
            "Timbre server is temporarily unavailable.",
        ),
        (404, _) => (
            failures::NOT_FOUND,
            RecoveryKind::NotFound,
            "Requested item was not found on the server.",
        ),
        _ => (
            failures::REQUEST_REJECTED,
            RecoveryKind::Internal,
            "Server rejected the request.",
        ),
    };

    let public_message = server_msg.unwrap_or(default_msg);
    let mut failure = ClientFailure::new(code, recovery, public_message).with_http_status(status);
    if let Some(sc) = server_code {
        failure = failure.with_server_code(sc);
    }
    Box::new(failure)
}

/// Plugin-side failures behind a healthy Timbre server; the 5xx they carry must
/// not read as a server outage.
fn is_source_failure_code(code: &str) -> bool {
    code.starts_with("plugin.")
        || matches!(
            code,
            "providers.unavailable" | "providers.upstream_error" | "providers.busy"
        )
}

pub(crate) fn invalid_response(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::INVALID_RESPONSE,
            RecoveryKind::Internal,
            "Received a malformed response from the Timbre server.",
        )
        .with_detail(detail),
    )
}
