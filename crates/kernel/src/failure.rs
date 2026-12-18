//! Stable failure codes, recovery classification, and client error envelope.

use crate::names;
use std::fmt;

/// Stable machine-readable failure code shaped `<crate>.<snake_case_name>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FailureCode(&'static str);

impl FailureCode {
    /// Validate a failure code, returning `None` when malformed.
    pub const fn try_new(code: &'static str) -> Option<Self> {
        if names::is_valid(code) {
            Some(Self(code))
        } else {
            None
        }
    }

    /// Construct a validated failure code constant, failing compilation on invalid names.
    ///
    /// # Panics
    /// Panics at compile time inside `const` declarations when `code` is not
    /// shaped `<crate>.<snake_case_name>`.
    #[expect(
        clippy::panic,
        reason = "invalid failure code constants must fail compilation at the declaration site"
    )]
    pub const fn new(code: &'static str) -> Self {
        match Self::try_new(code) {
            Some(valid) => valid,
            None => panic!("failure code must be <crate>.<snake_case_name>"),
        }
    }

    /// Return the static code text.
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// Return the `<crate>` prefix of this code.
    pub fn crate_prefix(self) -> &'static str {
        names::prefix_of(self.0)
    }
}

/// High-level recovery classification driving client recovery surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecoveryKind {
    /// Network timeout, DNS failure, or server unreachable (including 5xx).
    ServerUnreachable,
    /// Credential expired or device key revoked (401 / auth failure).
    AuthRevoked,
    /// Missing or moved remote resource (strictly 404).
    NotFound,
    /// Lossless stream stalled and fell back to transcoded playback.
    StreamFallback,
    /// Server reported unreadable folders during library scan.
    LibraryPermission,
    /// Unpinned self-signed LAN certificate or rotated server fingerprint.
    TlsPinMismatch,
    /// Optimistic concurrency conflict (409).
    Conflict,
    /// Track requires client-side CDM/DRM playback (`409 stream.client_drm`).
    ClientDrm,
    /// External provider account must be linked or re-linked (`plugin.relink_required`
    /// or `providers.relink_required`).
    ProviderAuthRequired,
    /// Provider will not stream this item for the account, for example a
    /// preview-only track (`providers.track_unavailable`).
    TrackUnavailable,
    /// Operation requires connectivity while offline.
    Offline,
    /// Unexpected client-side failure.
    Internal,
}

/// Details attached to a [`RecoveryKind::TlsPinMismatch`] failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsMismatch {
    /// Target `host:port` authority whose certificate failed verification.
    pub host_port: String,
    /// Observed leaf certificate SHA-256 fingerprint (64 lowercase hex chars).
    pub observed_sha256: String,
    /// Previously trusted SHA-256 fingerprint when a stored pin rotated.
    pub previous_sha256: Option<String>,
}

/// Cross-boundary client error carrying a stable code, recovery classification,
/// safe user-facing message, and optional server/HTTP metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientFailure {
    /// Stable client failure code.
    pub code: FailureCode,
    /// Recovery classification mapped by `RecoveryRouter`.
    pub recovery: RecoveryKind,
    /// User-safe description suitable for display in recovery surfaces.
    pub public_message: String,
    /// Optional upstream Timbre server `FailureCode` string.
    pub server_code: Option<String>,
    /// Optional structured reason from server envelope (`auth_expired`, `ip_blocked`, ...).
    pub server_reason: Option<String>,
    /// Optional retry delay hint in seconds from server circuit breaker or `Retry-After`.
    pub retry_after_secs: Option<u64>,
    /// Optional upstream HTTP status code.
    pub http_status: Option<u16>,
    /// Optional internal diagnostic detail (never rendered directly to users).
    pub detail: Option<String>,
    /// Optional TLS certificate mismatch details for LAN TOFU recovery prompts.
    pub tls_mismatch: Option<TlsMismatch>,
}

impl ClientFailure {
    /// Construct a new client failure with safe user message.
    pub fn new(
        code: FailureCode,
        recovery: RecoveryKind,
        public_message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            recovery,
            public_message: public_message.into(),
            server_code: None,
            server_reason: None,
            retry_after_secs: None,
            http_status: None,
            detail: None,
            tls_mismatch: None,
        }
    }

    /// Attach an upstream server failure code.
    #[must_use]
    pub fn with_server_code(mut self, server_code: impl Into<String>) -> Self {
        self.server_code = Some(server_code.into());
        self
    }

    /// Attach an upstream structured failure reason.
    #[must_use]
    pub fn with_server_reason(mut self, reason: impl Into<String>) -> Self {
        self.server_reason = Some(reason.into());
        self
    }

    /// Attach a retry-after backoff hint in seconds.
    #[must_use]
    pub const fn with_retry_after_secs(mut self, secs: u64) -> Self {
        self.retry_after_secs = Some(secs);
        self
    }

    /// Attach an upstream HTTP status code.
    #[must_use]
    pub fn with_http_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }

    /// Attach diagnostic detail for structured logs.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Attach TLS pin mismatch metadata.
    #[must_use]
    pub fn with_tls_mismatch(mut self, mismatch: TlsMismatch) -> Self {
        self.tls_mismatch = Some(mismatch);
        self
    }
}

impl fmt::Display for ClientFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.public_message)
    }
}

impl std::error::Error for ClientFailure {}

/// Result type used across client crate boundaries.
pub type Fallible<T = ()> = Result<T, Box<ClientFailure>>;

/// Failure codes owned by `timbre-client-kernel`.
pub mod codes {
    use super::FailureCode;

    /// An opaque identifier failed validation.
    pub const INVALID_ID: FailureCode = FailureCode::new("kernel.invalid_id");
    /// A wire sync cursor could not be parsed.
    pub const INVALID_CURSOR: FailureCode = FailureCode::new("kernel.invalid_cursor");
    /// A requested port capability is unavailable.
    pub const PORT_UNAVAILABLE: FailureCode = FailureCode::new("kernel.port_unavailable");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_failure_codes_and_preserves_metadata() {
        assert_eq!(codes::INVALID_ID.crate_prefix(), "kernel");
        for bad in ["", "nope", "Kernel.bad", "k.1bad", "k.a-b"] {
            assert!(FailureCode::try_new(bad).is_none(), "must reject {bad:?}");
        }

        let err = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::ServerUnreachable,
            "Server unavailable",
        )
        .with_http_status(503)
        .with_server_code("api.unavailable");
        assert_eq!(err.http_status, Some(503));
        assert_eq!(err.server_code.as_deref(), Some("api.unavailable"));
    }
}
