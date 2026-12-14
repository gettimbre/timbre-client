//! Real TLS handshakes against servers with different key-exchange and
//! version policies: the client connects only over TLS 1.3 with
//! `X25519MLKEM768` and a 256-bit suite, and refuses anything classical;
//! the public-web profile used for release downloads also accepts classical
//! groups but never TLS 1.2.

use bytes::Bytes;
use http::{Method, Response};
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rcgen::generate_simple_self_signed;
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::{NamedGroup, ProtocolVersion, ServerConfig, SupportedProtocolVersion};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use timbre_client_kernel::{Fallible, TofuPinStore};
use timbre_edge_http::{
    HttpClient, HttpClientConfig, HttpRequest, TlsProfile, canonical_host_port, sha256_hex,
};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use url::Url;

#[derive(Default)]
struct MemoryPinStore {
    pins: Mutex<HashMap<String, String>>,
}

impl TofuPinStore for MemoryPinStore {
    fn pin_for(&self, host_port: &str) -> Option<String> {
        self.pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(host_port)
            .cloned()
    }

    fn save_pin(&self, host_port: &str, sha256_hex: &str, _pinned_at_ms: u64) -> Fallible {
        self.pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(host_port.to_owned(), sha256_hex.to_owned());
        Ok(())
    }

    fn remove_pin(&self, host_port: &str) -> Fallible {
        self.pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(host_port);
        Ok(())
    }
}

/// What the server saw for the last completed handshake.
type Negotiated = Arc<Mutex<Option<(NamedGroup, ProtocolVersion, rustls::CipherSuite)>>>;

struct Server {
    addr: SocketAddr,
    fingerprint: String,
    negotiated: Negotiated,
    _rt: tokio::runtime::Runtime,
}

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn serve(
    provider: CryptoProvider,
    versions: &[&'static SupportedProtocolVersion],
) -> TestResult<Server> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let certified = generate_simple_self_signed(vec!["127.0.0.1".to_owned()])?;
    let cert_der: CertificateDer<'static> = certified.cert.der().clone();
    let fingerprint = sha256_hex(cert_der.as_ref());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        certified.signing_key.serialize_der(),
    ));
    let mut cfg = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(versions)?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)?;
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(cfg));
    let negotiated: Negotiated = Arc::default();
    let seen = Arc::clone(&negotiated);
    let listener = rt.block_on(TcpListener::bind("127.0.0.1:0"))?;
    let addr = listener.local_addr()?;
    rt.spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let conn = tls.get_ref().1;
                if let (Some(group), Some(version), Some(suite)) = (
                    conn.negotiated_key_exchange_group(),
                    conn.protocol_version(),
                    conn.negotiated_cipher_suite(),
                ) {
                    *seen.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some((group.name(), version, suite.suite()));
                }
                let svc = service_fn(|_req| async {
                    Ok::<_, std::convert::Infallible>(Response::new(Full::new(Bytes::from_static(
                        b"pq-ok",
                    ))))
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), svc)
                    .await;
            });
        }
    });
    Ok(Server {
        addr,
        fingerprint,
        negotiated,
        _rt: rt,
    })
}

fn get(server: &Server) -> Fallible<u16> {
    get_with(server, TlsProfile::TimbreServer)
}

fn get_with(server: &Server, tls_profile: TlsProfile) -> Fallible<u16> {
    let pins = Arc::new(MemoryPinStore::default());
    pins.save_pin(
        &canonical_host_port("127.0.0.1", server.addr.port()),
        &server.fingerprint,
        1,
    )?;
    let client = HttpClient::new(HttpClientConfig {
        pin_store: Some(pins),
        respect_env_proxy: false,
        tls_profile,
        ..HttpClientConfig::default()
    })?;
    let Ok(url) = Url::parse(&format!("https://{}/api/v1/capabilities", server.addr)) else {
        return Ok(0);
    };
    let resp = client.send_blocking(HttpRequest {
        method: Method::GET,
        url,
        headers: Vec::new(),
        body: Bytes::new(),
        timeout: Some(Duration::from_secs(5)),
        max_body_bytes: None,
    })?;
    Ok(resp.status)
}

fn with_groups(groups: Vec<&'static dyn rustls::crypto::SupportedKxGroup>) -> CryptoProvider {
    CryptoProvider {
        kx_groups: groups,
        ..aws_lc_rs::default_provider()
    }
}

fn assert_refused(server: &Server) {
    let code = get(server).err().map(|e| e.code.as_str().to_owned());
    assert_eq!(code.as_deref(), Some("http.tls_failed"));
    assert!(
        server
            .negotiated
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    );
}

#[test]
fn negotiates_x25519mlkem768_over_tls13_with_a_256_bit_suite() {
    // A server listing the classical group first, as a PQ "prefer" policy may.
    let server = serve(
        with_groups(vec![kx_group::X25519, kx_group::X25519MLKEM768]),
        &[&rustls::version::TLS13, &rustls::version::TLS12],
    )
    .unwrap();
    assert_eq!(get(&server).unwrap(), 200);
    let (group, version, suite) = server
        .negotiated
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .expect("handshake recorded");
    assert_eq!(group, NamedGroup::X25519MLKEM768);
    assert_eq!(version, ProtocolVersion::TLSv1_3);
    assert!(matches!(
        suite,
        rustls::CipherSuite::TLS13_AES_256_GCM_SHA384
            | rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256
    ));
}

#[test]
fn refuses_a_classical_only_server() {
    let server = serve(
        with_groups(vec![kx_group::X25519, kx_group::SECP256R1]),
        &[&rustls::version::TLS13],
    )
    .unwrap();
    assert_refused(&server);
}

#[test]
fn refuses_a_tls12_only_server() {
    let server = serve(aws_lc_rs::default_provider(), &[&rustls::version::TLS12]).unwrap();
    assert_refused(&server);
}

#[test]
fn refuses_a_server_with_only_128_bit_suites() {
    let server = serve(
        CryptoProvider {
            cipher_suites: vec![cipher_suite::TLS13_AES_128_GCM_SHA256],
            ..aws_lc_rs::default_provider()
        },
        &[&rustls::version::TLS13],
    )
    .unwrap();
    assert_refused(&server);
}

#[test]
fn refusal_names_the_post_quantum_requirement() {
    let server = serve(
        with_groups(vec![kx_group::X25519]),
        &[&rustls::version::TLS13],
    )
    .unwrap();
    let err = get(&server).expect_err("classical server must be refused");
    assert!(err.public_message.contains("X25519MLKEM768"), "{err:?}");
}

fn negotiated_group(server: &Server) -> Option<NamedGroup> {
    server
        .negotiated
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .map(|(group, _, _)| group)
}

#[test]
fn public_web_profile_accepts_classical_hosts_but_still_prefers_hybrid() {
    let classical = serve(
        with_groups(vec![kx_group::X25519, kx_group::SECP256R1]),
        &[&rustls::version::TLS13],
    )
    .unwrap();
    assert_eq!(get_with(&classical, TlsProfile::PublicWeb).unwrap(), 200);
    assert_eq!(negotiated_group(&classical), Some(NamedGroup::X25519));

    let hybrid = serve(
        with_groups(vec![kx_group::X25519, kx_group::X25519MLKEM768]),
        &[&rustls::version::TLS13],
    )
    .unwrap();
    assert_eq!(get_with(&hybrid, TlsProfile::PublicWeb).unwrap(), 200);
    assert_eq!(negotiated_group(&hybrid), Some(NamedGroup::X25519MLKEM768));
}

#[test]
fn public_web_profile_still_refuses_tls12() {
    let server = serve(aws_lc_rs::default_provider(), &[&rustls::version::TLS12]).unwrap();
    assert!(get_with(&server, TlsProfile::PublicWeb).is_err());
}
