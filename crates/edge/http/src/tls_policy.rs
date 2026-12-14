//! TLS policy for client connections to a Timbre server, matching the
//! server's ADR-0002 post-quantum profile: TLS 1.3 only, 256-bit suites,
//! and hybrid `X25519MLKEM768` as the only key exchange. A server or proxy
//! without it fails the handshake instead of falling back to `X25519`.

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::{RootCertStore, SupportedProtocolVersion};
use rustls_platform_verifier::Verifier as PlatformVerifier;
use std::sync::Arc;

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

/// Which TLS policy an [`crate::HttpClient`] speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TlsProfile {
    /// ADR-0002 profile for Timbre servers: `X25519MLKEM768` only.
    #[default]
    TimbreServer,
    /// Public HTTPS services that do not offer hybrid key exchange yet (the
    /// GitHub release hosts): TLS 1.3 with `X25519MLKEM768` offered first
    /// and `X25519` / `secp256r1` accepted. Certificates are verified
    /// against the compiled-in Mozilla root set (`webpki-roots`), so a root
    /// added to the OS store by TLS inspection, antivirus or a debugging
    /// proxy cannot vouch for the release hosts.
    PublicWeb,
}

/// Certificate verifier for `profile`: the OS store for Timbre servers
/// (which may use a private CA), the Mozilla set for public hosts.
pub(crate) fn verifier_for(
    profile: TlsProfile,
    provider: &Arc<CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>, String> {
    match profile {
        TlsProfile::TimbreServer => PlatformVerifier::new(Arc::clone(provider))
            .map(|v| Arc::new(v) as Arc<dyn ServerCertVerifier>)
            .map_err(|err| err.to_string()),
        TlsProfile::PublicWeb => {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
                .build()
                .map(|v| v as Arc<dyn ServerCertVerifier>)
                .map_err(|err| err.to_string())
        }
    }
}

/// Crypto provider for `profile`.
pub(crate) fn provider_for(profile: TlsProfile) -> CryptoProvider {
    match profile {
        TlsProfile::TimbreServer => pq_provider(),
        TlsProfile::PublicWeb => CryptoProvider {
            kx_groups: vec![
                kx_group::X25519MLKEM768,
                kx_group::X25519,
                kx_group::SECP256R1,
            ],
            ..aws_lc_rs::default_provider()
        },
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

#[cfg(test)]
mod tests {
    use super::{TlsProfile, provider_for, verifier_for};
    use std::sync::Arc;

    #[test]
    fn public_web_trusts_only_the_compiled_in_roots() {
        let provider = Arc::new(provider_for(TlsProfile::PublicWeb));
        let verifier = verifier_for(TlsProfile::PublicWeb, &provider).unwrap();
        assert!(
            format!("{verifier:?}").starts_with("WebPkiServerVerifier"),
            "{verifier:?}"
        );
    }
}
