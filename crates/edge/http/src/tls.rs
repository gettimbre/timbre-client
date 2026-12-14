//! Post-quantum TLS (`aws-lc-rs`, TLS 1.3 with `X25519MLKEM768` only) with OS CA
//! verification and LAN TOFU pinning.

use crate::events::{failures, log_events};
use crate::tls_policy::{PROTOCOL_VERSIONS, TlsProfile, handshake_failed_message, provider_for};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use rustls_platform_verifier::Verifier as PlatformVerifier;
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, RecoveryKind, TlsMismatch, TofuPinStore,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

/// Shared TLS context reusing one `aws-lc-rs` crypto provider and OS verifier.
pub(crate) struct TlsContext {
    provider: Arc<CryptoProvider>,
    platform: Arc<PlatformVerifier>,
    pin_store: Option<Arc<dyn TofuPinStore>>,
    logger: Arc<dyn Logger>,
}

impl TlsContext {
    /// Initialize the `aws-lc-rs` PQ-TLS provider and OS certificate verifier.
    ///
    /// # Errors
    /// Returns `http.tls_failed` if the OS certificate store cannot be initialized.
    pub(crate) fn new(
        pin_store: Option<Arc<dyn TofuPinStore>>,
        logger: Arc<dyn Logger>,
        profile: TlsProfile,
    ) -> Fallible<Self> {
        let provider = Arc::new(provider_for(profile));
        let platform = PlatformVerifier::new(Arc::clone(&provider)).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::TLS_FAILED,
                    RecoveryKind::Internal,
                    "Failed to initialize OS TLS certificate verifier.",
                )
                .with_detail(err.to_string()),
            )
        })?;
        Ok(Self {
            provider,
            platform: Arc::new(platform),
            pin_store,
            logger,
        })
    }

    /// Perform a TLS 1.3 `X25519MLKEM768` handshake with ALPN `h2` / `http/1.1` and LAN TOFU fallback.
    pub(crate) async fn connect<S>(
        &self,
        host: &str,
        port: u16,
        stream: S,
    ) -> Fallible<TlsStream<S>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let host_port = canonical_host_port(host, port);
        let mismatch_slot = Arc::new(Mutex::new(None));
        let verifier = Arc::new(TofuCertVerifier {
            provider: Arc::clone(&self.provider),
            platform: Arc::clone(&self.platform),
            host_port: host_port.clone(),
            pin_store: self.pin_store.clone(),
            mismatch_slot: Arc::clone(&mismatch_slot),
            logger: Arc::clone(&self.logger),
        });

        let mut config = ClientConfig::builder_with_provider(Arc::clone(&self.provider))
            .with_protocol_versions(PROTOCOL_VERSIONS)
            .map_err(|err| {
                Box::new(
                    ClientFailure::new(
                        failures::TLS_FAILED,
                        RecoveryKind::Internal,
                        "Failed to configure TLS protocol versions.",
                    )
                    .with_detail(err.to_string()),
                )
            })?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

        let sni_host = host.trim_matches(['[', ']']).to_owned();
        let server_name = ServerName::try_from(sni_host).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::INVALID_URL,
                    RecoveryKind::Internal,
                    "Invalid TLS server hostname.",
                )
                .with_detail(err.to_string()),
            )
        })?;

        let connector = TlsConnector::from(Arc::new(config));
        match connector.connect(server_name, stream).await {
            Ok(tls_stream) => Ok(tls_stream),
            Err(io_err) => {
                let captured = mismatch_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(mismatch) = captured {
                    let message = if mismatch.previous_sha256.is_some() {
                        format!(
                            "TLS certificate for {} changed (SHA-256 {}). Confirm rotation before trusting.",
                            mismatch.host_port, mismatch.observed_sha256
                        )
                    } else {
                        format!(
                            "TLS certificate for {} is not trusted by the OS store (SHA-256 {}).",
                            mismatch.host_port, mismatch.observed_sha256
                        )
                    };
                    return Err(Box::new(
                        ClientFailure::new(
                            failures::TLS_PIN_MISMATCH,
                            RecoveryKind::TlsPinMismatch,
                            message,
                        )
                        .with_tls_mismatch(mismatch)
                        .with_detail(io_err.to_string()),
                    ));
                }
                Err(Box::new(
                    ClientFailure::new(
                        failures::TLS_FAILED,
                        RecoveryKind::ServerUnreachable,
                        handshake_failed_message(&host_port, &io_err.to_string()),
                    )
                    .with_detail(io_err.to_string()),
                ))
            }
        }
    }
}

struct TofuCertVerifier {
    provider: Arc<CryptoProvider>,
    platform: Arc<PlatformVerifier>,
    host_port: String,
    pin_store: Option<Arc<dyn TofuPinStore>>,
    mismatch_slot: Arc<Mutex<Option<TlsMismatch>>>,
    logger: Arc<dyn Logger>,
}

impl fmt::Debug for TofuCertVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TofuCertVerifier")
            .field("host_port", &self.host_port)
            .finish_non_exhaustive()
    }
}

impl TofuCertVerifier {
    fn verify_leaf_constraints(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<(), TlsError> {
        let mut anchors = vec![end_entity.clone().into_owned()];
        if let Some(root) = intermediates.last() {
            anchors.push(root.clone().into_owned());
        }
        let anchored = PlatformVerifier::new_with_extra_roots(anchors, Arc::clone(&self.provider))?;
        match anchored.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            // Default `timbre init` self-signed certs only list `localhost` and
            // `127.0.0.1` SANs, so LAN clients connecting by IP hit NotValidForName
            // after anchoring the leaf. Allow UnknownIssuer and NotValidForName
            // under explicit host:port SHA-256 TOFU pinning while keeping hard
            // rejections for Revoked, BadSignature, BadEncoding, Expired,
            // NotValidYet, and InvalidPurpose.
            Ok(_)
            | Err(TlsError::InvalidCertificate(
                CertificateError::UnknownIssuer
                | CertificateError::NotValidForName
                | CertificateError::NotValidForNameContext { .. },
            )) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

impl ServerCertVerifier for TofuCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let Err(platform_err) = self.platform.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) else {
            return Ok(ServerCertVerified::assertion());
        };

        let Some(pin_store) = self.pin_store.as_ref() else {
            return Err(platform_err);
        };

        if !is_tofu_eligible_error(&platform_err) {
            return Err(platform_err);
        }

        // Re-verify with the presented leaf/root temporarily anchored so expiry,
        // revocation, EKU, and signature errors are never hidden behind UnknownIssuer.
        self.verify_leaf_constraints(end_entity, intermediates, server_name, ocsp_response, now)?;

        let observed = sha256_hex(end_entity.as_ref());
        let stored = pin_store
            .pin_for(&self.host_port)
            .map(|pin| normalize_hex_pin(&pin));

        if let Some(pinned) = stored.as_deref()
            && constant_time_eq(observed.as_bytes(), pinned.as_bytes())
        {
            if self
                .logger
                .enabled(Level::Info, log_events::TLS_PIN_ACCEPTED)
            {
                self.logger.emit(
                    Level::Info,
                    log_events::TLS_PIN_ACCEPTED,
                    &[
                        ("host_port", self.host_port.as_str().log_value()),
                        ("sha256", observed.as_str().log_value()),
                    ],
                );
            }
            return Ok(ServerCertVerified::assertion());
        }

        let is_rotation = stored.is_some();
        if self
            .logger
            .enabled(Level::Warn, log_events::TLS_PIN_REJECTED)
        {
            self.logger.emit(
                Level::Warn,
                log_events::TLS_PIN_REJECTED,
                &[
                    ("host_port", self.host_port.as_str().log_value()),
                    ("sha256", observed.as_str().log_value()),
                    ("rotation", is_rotation.log_value()),
                ],
            );
        }
        *self
            .mismatch_slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(TlsMismatch {
            host_port: self.host_port.clone(),
            observed_sha256: observed,
            previous_sha256: stored,
        });
        Err(TlsError::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer,
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn is_tofu_eligible_error(err: &TlsError) -> bool {
    match err {
        TlsError::InvalidCertificate(CertificateError::UnknownIssuer) => true,
        // Some OS verifiers report untrusted self-signed roots as `Other(...)`;
        // hard errors (Revoked, BadSignature, BadEncoding, InvalidPurpose,
        // NotValidForName, Expired, NotValidYet) map to distinct variants and
        // are never TOFU-eligible.
        TlsError::InvalidCertificate(CertificateError::Other(other)) => {
            let msg = other.to_string().to_ascii_lowercase();
            msg.contains("untrusted")
                || msg.contains("not trusted")
                || msg.contains("self-signed")
                || msg.contains("self signed")
                || msg.contains("unknown issuer")
        }
        _ => false,
    }
}

/// Format a canonical lowercase `host:port` authority key used for TOFU pin lookup.
pub fn canonical_host_port(host: &str, port: u16) -> String {
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if lower.contains(':') {
        format!("[{lower}]:{port}")
    } else {
        format!("{lower}:{port}")
    }
}

/// Compute lowercase 64-character SHA-256 hex digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let hi = nibble_hex(byte >> 4);
        let lo = nibble_hex(byte & 0x0f);
        hex.push(hi);
        hex.push(lo);
    }
    hex
}

fn nibble_hex(value: u8) -> char {
    match value {
        0..=9 => char::from(b'0' + value),
        10..=15 => char::from(b'a' + (value - 10)),
        _ => '0',
    }
}

/// Normalize a user-provided SHA-256 pin string by stripping colons/spaces and lowercasing.
pub fn normalize_hex_pin(raw: &str) -> String {
    raw.bytes()
        .filter(|b| *b != b':' && !b.is_ascii_whitespace())
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect()
}

/// Constant-time byte slice equality check for fixed-length pin comparison.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}
