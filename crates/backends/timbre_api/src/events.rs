//! Failure codes, log events, and HTTP error envelope classification for `timbre-backend-api`.

use serde::Deserialize;
use timbre_client_kernel::{ClientFailure, FailureCode, LogEvent, RecoveryKind, ServerFailure};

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
    /// External provider account must be linked or re-linked (`plugin.relink_required` or
    /// `providers.relink_required`).
    pub const PROVIDER_AUTH_REQUIRED: FailureCode =
        FailureCode::new("timbre_api.provider_auth_required");
    /// Server reported unreadable library root permissions.
    pub const LIBRARY_PERMISSION: FailureCode = FailureCode::new("timbre_api.library_permission");
    /// Server returned `408`, `429`, or `5xx` without a code it explains.
    pub const SERVER_UNAVAILABLE: FailureCode = FailureCode::new("timbre_api.server_unavailable");
    /// A provider plugin timed out, crashed, or its upstream or media host
    /// failed; the Timbre server itself answered.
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
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    retry_after_secs: Option<u64>,
}

/// Parse Timbre's `{ "error": { "code", "message", "reason?", "retry_after_secs?" } }`
/// envelope and HTTP status into a classified [`ClientFailure`]. Never masks
/// `5xx`/`429`/`408` as `404`.
pub(crate) fn classify_http_error(status: u16, body: &[u8]) -> Box<ClientFailure> {
    let parsed = serde_json::from_slice::<ErrorEnvelope>(body).ok();
    classify_error_code_with_meta(
        status,
        parsed.as_ref().map(|e| e.error.code.as_str()),
        parsed.as_ref().map(|e| e.error.message.as_str()),
        parsed.as_ref().and_then(|e| e.error.reason.as_deref()),
        parsed.as_ref().and_then(|e| e.error.retry_after_secs),
    )
}

/// Classify a failure from its status and server code alone, as carried by
/// `X-Timbre-Error-Code` on bodiless `HEAD` responses.
#[cfg(test)]
pub(crate) fn classify_error_code(
    status: u16,
    server_code: Option<&str>,
    server_msg: Option<&str>,
) -> Box<ClientFailure> {
    classify_error_code_with_meta(status, server_code, server_msg, None, None)
}

/// Classify a failure from status, code, message, structured `reason`, and
/// optional `retry_after_secs` hint.
pub(crate) fn classify_error_code_with_meta(
    status: u16,
    server_code: Option<&str>,
    server_msg: Option<&str>,
    reason: Option<&str>,
    retry_after_secs: Option<u64>,
) -> Box<ClientFailure> {
    let class = ServerFailure::classify_with_reason(status, server_code, reason);
    let (code, default_msg) = match class {
        ServerFailure::ProviderRelink => (
            failures::PROVIDER_AUTH_REQUIRED,
            "Link or reconnect your external provider account to access this item.",
        ),
        ServerFailure::ClientDrm => (
            failures::CLIENT_DRM,
            "This track requires client-side DRM playback and cannot be streamed here.",
        ),
        ServerFailure::TrackUnavailable => (
            failures::TRACK_UNAVAILABLE,
            "This track cannot be played from its source with your account.",
        ),
        ServerFailure::NotSupported => (
            failures::REQUEST_REJECTED,
            "This source does not support that feature.",
        ),
        ServerFailure::Conflict => (
            failures::CONFLICT,
            "Resource was modified on another device.",
        ),
        ServerFailure::SetupRefused => (
            failures::REQUEST_REJECTED,
            "The source refused this setup request.",
        ),
        ServerFailure::SourceTimeout => (
            failures::SOURCE_FAILED,
            "The source did not answer in time. Try again in a moment.",
        ),
        ServerFailure::SourceBusy | ServerFailure::SourceFailed => (
            failures::SOURCE_FAILED,
            "The source failed to answer this request.",
        ),
        ServerFailure::SourceNotFound => {
            (failures::NOT_FOUND, "The source no longer has this item.")
        }
        ServerFailure::UpstreamFetch => (
            failures::SOURCE_FAILED,
            "The source's media host failed to answer.",
        ),
        ServerFailure::FeatureUnavailable => (
            failures::REQUEST_REJECTED,
            "This server does not offer that feature.",
        ),
        ServerFailure::AuthRevoked => (
            failures::UNAUTHORIZED,
            "Authentication failed or device key was revoked.",
        ),
        ServerFailure::LibraryPermission => (
            failures::LIBRARY_PERMISSION,
            "Server library root permissions prevented reading media.",
        ),
        ServerFailure::ServerUnavailable => (
            failures::SERVER_UNAVAILABLE,
            "Timbre server is temporarily unavailable.",
        ),
        ServerFailure::NotFound => (
            failures::NOT_FOUND,
            "Requested item was not found on the server.",
        ),
        ServerFailure::Rejected => (failures::REQUEST_REJECTED, "Server rejected the request."),
    };

    let reason_msg = reason_message(reason, retry_after_secs);
    let public_message = match (reason_msg, server_msg) {
        (Some(clear), _) => clear,
        (None, Some(msg)) => msg.to_owned(),
        (None, None) => default_msg.to_owned(),
    };
    let mut failure =
        ClientFailure::new(code, class.recovery(), public_message).with_http_status(status);
    if let Some(sc) = server_code {
        failure = failure.with_server_code(sc);
    }
    if let Some(r) = reason.filter(|r| !r.is_empty()) {
        failure = failure.with_server_reason(r);
    }
    if let Some(secs) = retry_after_secs {
        failure = failure.with_retry_after_secs(secs);
    }
    Box::new(failure)
}

fn reason_message(reason: Option<&str>, retry_after_secs: Option<u64>) -> Option<String> {
    let retry_suffix = retry_after_secs.map(|secs| {
        if secs >= 60 {
            format!(" Retrying automatically in ~{}m.", secs.div_ceil(60))
        } else {
            format!(" Retrying automatically in {secs}s.")
        }
    });
    match reason? {
        "auth_expired" | "relink_required" => {
            Some("Your provider session expired. Re-login in Sources to resume.".to_owned())
        }
        "ip_blocked" | "bot_check" | "rate_limited" => Some(format!(
            "This source is rate-limited or blocked by upstream.{}",
            retry_suffix.unwrap_or_default()
        )),
        "provider_degraded" => Some(format!(
            "This source is temporarily degraded and skipped automatically.{}",
            retry_suffix.unwrap_or_default()
        )),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_codes_pick_the_client_failure() {
        for (status, code, want, recovery) in [
            (
                409,
                "plugin.relink_required",
                failures::PROVIDER_AUTH_REQUIRED,
                RecoveryKind::ProviderAuthRequired,
            ),
            (
                404,
                "plugin.not_found",
                failures::NOT_FOUND,
                RecoveryKind::NotFound,
            ),
            (
                503,
                "providers.vault_unavailable",
                failures::REQUEST_REJECTED,
                RecoveryKind::Internal,
            ),
            (
                504,
                "fetch.timeout",
                failures::SOURCE_FAILED,
                RecoveryKind::Internal,
            ),
            (
                501,
                "api.unavailable",
                failures::REQUEST_REJECTED,
                RecoveryKind::Internal,
            ),
        ] {
            let failure = classify_error_code(status, Some(code), None);
            assert_eq!(failure.code, want, "{code}");
            assert_eq!(failure.recovery, recovery, "{code}");
            assert_eq!(failure.server_code.as_deref(), Some(code));
        }
    }

    #[test]
    fn http_error_envelope_preserves_reason_and_retry_after_with_clear_copy() {
        let body = br#"{"error":{"code":"providers.unavailable","message":"The music provider returned an error.","reason":"ip_blocked","retry_after_secs":300}}"#;
        let err = classify_http_error(503, body);
        assert_eq!(err.code, failures::SOURCE_FAILED);
        assert_eq!(err.server_reason.as_deref(), Some("ip_blocked"));
        assert_eq!(err.retry_after_secs, Some(300));
        assert!(err.public_message.contains("rate-limited or blocked"));
        assert!(err.public_message.contains("~5m"));

        let auth_body = br#"{"error":{"code":"plugin.rpc_error","message":"The music provider returned an error.","reason":"auth_expired"}}"#;
        let auth_err = classify_http_error(502, auth_body);
        assert_eq!(auth_err.code, failures::PROVIDER_AUTH_REQUIRED);
        assert_eq!(auth_err.recovery, RecoveryKind::ProviderAuthRequired);
        assert_eq!(auth_err.server_reason.as_deref(), Some("auth_expired"));
        assert!(auth_err.public_message.contains("Re-login in Sources"));
    }
}
