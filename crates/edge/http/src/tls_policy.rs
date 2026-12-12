//! TLS policy for client connections to a Timbre server, matching the
//! server's ADR-0002 post-quantum profile: TLS 1.3 only, 256-bit suites,
//! and hybrid `X25519MLKEM768` as the only key exchange. A server or proxy
//! without it fails the handshake instead of falling back to `X25519`.

use rustls::SupportedProtocolVersion;
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};

/// Protocol versions the client offers.
pub(crate) static PROTOCOL_VERSIONS: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];

/// `aws-lc-rs` restricted to `X25519MLKEM768` and the two 256-bit TLS 1.3 suites.
pub(crate) fn pq_provider() -> CryptoProvider {
    CryptoProvider {
        cipher_suites: vec![
            cipher_suite::TLS13_AES_256_GCM_SHA384,
            cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
        ],
        kx_groups: vec![kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    }
}

/// User-facing handshake failure text; names the requirement when the
/// server's alert says it could not agree on parameters.
pub(crate) fn handshake_failed_message(host_port: &str, detail: &str) -> String {
    const PARAMETER_ALERTS: [&str; 4] = [
        "HandshakeFailure",
        "ProtocolVersion",
        "IllegalParameter",
        "InsufficientSecurity",
    ];
    if PARAMETER_ALERTS.iter().any(|a| detail.contains(a)) {
        format!(
            "TLS handshake with {host_port} failed: the server must offer TLS 1.3 with post-quantum key exchange (X25519MLKEM768)."
        )
    } else {
        format!("TLS handshake with {host_port} failed.")
    }
}
