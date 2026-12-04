//! Failure codes and structured log events owned by `timbre-edge-http`.

use timbre_client_kernel::{FailureCode, LogEvent};

/// Failure codes owned by `timbre-edge-http`.
pub mod failures {
    use super::FailureCode;

    /// Target or proxy URL could not be parsed.
    pub const INVALID_URL: FailureCode = FailureCode::new("http.invalid_url");
    /// TCP connection or socket I/O failed.
    pub const CONNECT_FAILED: FailureCode = FailureCode::new("http.connect_failed");
    /// Connect or request timeout elapsed.
    pub const REQUEST_TIMEOUT: FailureCode = FailureCode::new("http.request_timeout");
    /// Untrusted LAN certificate or rotated SHA-256 pin.
    pub const TLS_PIN_MISMATCH: FailureCode = FailureCode::new("http.tls_pin_mismatch");
    /// Non-pin TLS handshake or configuration failure.
    pub const TLS_FAILED: FailureCode = FailureCode::new("http.tls_failed");
    /// HTTP proxy `CONNECT` tunnel failed.
    pub const PROXY_FAILED: FailureCode = FailureCode::new("http.proxy_failed");
    /// Response body exceeded configured byte cap.
    pub const BODY_TOO_LARGE: FailureCode = FailureCode::new("http.body_too_large");
    /// Malformed HTTP response or framing error.
    pub const PROTOCOL_ERROR: FailureCode = FailureCode::new("http.protocol_error");
    /// Malformed or invalid byte-range header.
    pub const RANGE_INVALID: FailureCode = FailureCode::new("http.range_invalid");
    /// In-flight range fetch aborted due to generation bump.
    pub const CANCELLED: FailureCode = FailureCode::new("http.cancelled");
    /// Internal async runtime initialization or dispatch failure.
    pub const RUNTIME_FAILED: FailureCode = FailureCode::new("http.runtime_failed");
}

/// Structured log events emitted by `timbre-edge-http`.
pub mod log_events {
    use super::LogEvent;

    /// An outbound HTTP request completed.
    pub const REQUEST_SENT: LogEvent = LogEvent::new("http.request_sent");
    /// A LAN server certificate matched its stored SHA-256 TOFU pin.
    pub const TLS_PIN_ACCEPTED: LogEvent = LogEvent::new("http.tls_pin_accepted");
    /// A server certificate failed platform verification and had no matching TOFU pin.
    pub const TLS_PIN_REJECTED: LogEvent = LogEvent::new("http.tls_pin_rejected");
    /// Pooled HTTP/1.1 and HTTP/2 connections were dropped after network or wake change.
    pub const CONNECTIONS_RESET: LogEvent = LogEvent::new("http.connections_reset");
    /// An in-flight range prefetch was cancelled by a generation bump.
    pub const PREFETCH_CANCELLED: LogEvent = LogEvent::new("http.prefetch_cancelled");
    /// A concurrent artwork request deduplicated onto an existing in-flight fetch.
    pub const ART_DEDUP_HIT: LogEvent = LogEvent::new("http.art_dedup_hit");
}
