//! Local self-signed HTTPS TOFU certificate pinning, rotation, and redaction tests.

use bytes::Bytes;
use http::{Method, Response};
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rcgen::{CertificateParams, KeyPair, date_time_ymd, generate_simple_self_signed};
use rustls::ServerConfig;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{Fallible, REDACTED, RecoveryKind, TofuPinStore};
use timbre_edge_http::{
    HttpClient, HttpClientConfig, HttpRequest, canonical_host_port, failures,
    redact_headers_for_log, sha256_hex,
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

fn generate_cert_acceptor_for(sans: Vec<String>) -> (TlsAcceptor, String) {
    let Ok(certified) = generate_simple_self_signed(sans) else {
        unreachable!();
    };
    let cert_der: CertificateDer<'static> = certified.cert.der().clone();
    let fingerprint = sha256_hex(cert_der.as_ref());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        certified.signing_key.serialize_der(),
    ));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let Ok(config) = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|b| {
            b.with_no_client_auth()
                .with_single_cert(vec![cert_der], key_der)
        })
    else {
        unreachable!();
    };
    (TlsAcceptor::from(Arc::new(config)), fingerprint)
}

fn get(url: &Url) -> HttpRequest {
    HttpRequest {
        method: Method::GET,
        url: url.clone(),
        headers: Vec::new(),
        body: Bytes::new(),
        timeout: None,
        max_body_bytes: None,
    }
}

fn generate_cert_acceptor() -> (TlsAcceptor, String) {
    generate_cert_acceptor_for(vec!["127.0.0.1".to_owned()])
}

fn spawn_rotatable_tls_server_on(
    rt: &tokio::runtime::Handle,
    bind_addr: SocketAddr,
    acceptor_slot: Arc<Mutex<TlsAcceptor>>,
) -> SocketAddr {
    rt.block_on(async move {
        let listener = match TcpListener::bind(bind_addr).await {
            Ok(listener) => listener,
            Err(err) => unreachable!("bind {bind_addr}: {err}"),
        };
        let Ok(addr) = listener.local_addr() else {
            unreachable!();
        };
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let svc = service_fn(|_req| async {
                        Ok::<_, std::convert::Infallible>(Response::new(Full::new(
                            Bytes::from_static(b"hello-tofu"),
                        )))
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(tls), svc)
                        .await;
                });
            }
        });
        addr
    })
}

fn spawn_rotatable_tls_server(
    rt: &tokio::runtime::Handle,
    acceptor_slot: Arc<Mutex<TlsAcceptor>>,
) -> SocketAddr {
    spawn_rotatable_tls_server_on(rt, (Ipv4Addr::LOCALHOST, 0).into(), acceptor_slot)
}

#[test]
fn self_signed_tls_enforces_tofu_pin_and_detects_certificate_rotation() {
    let pins = Arc::new(MemoryPinStore::default());
    let client = HttpClient::new(HttpClientConfig {
        pin_store: Some(Arc::clone(&pins) as Arc<dyn TofuPinStore>),
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .expect("http client builds");

    let (acceptor_v1, fp_v1) = generate_cert_acceptor();
    let slot = Arc::new(Mutex::new(acceptor_v1));
    let addr = spawn_rotatable_tls_server(&client.runtime_handle(), Arc::clone(&slot));
    let url = Url::parse(&format!("https://127.0.0.1:{}/ping", addr.port())).unwrap();
    let authority = canonical_host_port("127.0.0.1", addr.port());

    let make_req = || get(&url);

    // 1. Unpinned self-signed server -> TlsPinMismatch with exact SHA-256 and previous == None.
    let err1 = client
        .send_blocking(make_req())
        .expect_err("must reject unpinned cert");
    assert_eq!(err1.code, failures::TLS_PIN_MISMATCH);
    assert_eq!(err1.recovery, RecoveryKind::TlsPinMismatch);
    let info1 = err1.tls_mismatch.as_ref().expect("tls mismatch details");
    assert_eq!(info1.host_port, authority);
    assert_eq!(info1.observed_sha256, fp_v1);
    assert_eq!(info1.previous_sha256, None);

    // 2. Pin v1 -> request succeeds.
    pins.save_pin(&authority, &fp_v1, 1_000).unwrap();
    let ok1 = client
        .send_blocking(make_req())
        .expect("pinned cert accepted");
    assert_eq!(ok1.status, 200);
    assert_eq!(ok1.body.as_ref(), b"hello-tofu");

    // 3. Rotate server certificate & reset pooled connections -> TlsPinMismatch reporting rotation.
    let (acceptor_v2, fp_v2) = generate_cert_acceptor();
    assert_ne!(fp_v1, fp_v2);
    *slot.lock().unwrap() = acceptor_v2;
    client.reset_connections();

    let err2 = client
        .send_blocking(make_req())
        .expect_err("must reject rotated cert");
    assert_eq!(err2.recovery, RecoveryKind::TlsPinMismatch);
    let info2 = err2
        .tls_mismatch
        .as_ref()
        .expect("rotation mismatch details");
    assert_eq!(info2.observed_sha256, fp_v2);
    assert_eq!(info2.previous_sha256.as_deref(), Some(fp_v1.as_str()));

    // 4. Pin v2 -> succeeds again.
    pins.save_pin(&authority, &fp_v2, 2_000).unwrap();
    let ok2 = client
        .send_blocking(make_req())
        .expect("updated pin accepted");
    assert_eq!(ok2.status, 200);
}

#[test]
fn redacts_sensitive_auth_headers_for_logging() {
    let headers = vec![
        ("Authorization".to_owned(), "Bearer top-secret".to_owned()),
        ("X-Timbre-Key".to_owned(), "dev-key-secret".to_owned()),
        ("Content-Type".to_owned(), "application/json".to_owned()),
    ];
    let safe = redact_headers_for_log(&headers);
    assert_eq!(
        safe,
        vec![
            ("Authorization", REDACTED),
            ("X-Timbre-Key", REDACTED),
            ("Content-Type", "application/json"),
        ]
    );
}

fn generate_expired_cert_acceptor(sans: Vec<String>) -> (TlsAcceptor, String) {
    let Ok(mut params) = CertificateParams::new(sans) else {
        unreachable!();
    };
    params.not_before = date_time_ymd(2020, 1, 1);
    params.not_after = date_time_ymd(2021, 1, 1);
    let Ok(key) = KeyPair::generate() else {
        unreachable!();
    };
    let Ok(cert) = params.self_signed(&key) else {
        unreachable!();
    };
    let cert_der: CertificateDer<'static> = cert.der().clone();
    let fingerprint = sha256_hex(cert_der.as_ref());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let Ok(config) = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|b| {
            b.with_no_client_auth()
                .with_single_cert(vec![cert_der], key_der)
        })
    else {
        unreachable!();
    };
    (TlsAcceptor::from(Arc::new(config)), fingerprint)
}

#[test]
fn rejects_untrusted_when_no_pin_store_and_blocks_expired_even_when_pinned() {
    // 1. pin_store == None -> TLS_FAILED, NEVER TlsPinMismatch prompt.
    let no_pin_client = HttpClient::new(HttpClientConfig {
        pin_store: None,
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let (acceptor_ok, _) = generate_cert_acceptor();
    let addr_ok = spawn_rotatable_tls_server(
        &no_pin_client.runtime_handle(),
        Arc::new(Mutex::new(acceptor_ok)),
    );
    let url_ok = Url::parse(&format!("https://127.0.0.1:{}/ping", addr_ok.port())).unwrap();
    let err_no_pin = no_pin_client
        .send_blocking(get(&url_ok))
        .expect_err("must fail without pin store");
    assert_eq!(err_no_pin.code, failures::TLS_FAILED);
    assert_eq!(err_no_pin.recovery, RecoveryKind::ServerUnreachable);
    assert!(err_no_pin.tls_mismatch.is_none());

    // 2. Expired self-signed cert MUST fail with TLS_FAILED even when pinned.
    let pins = Arc::new(MemoryPinStore::default());
    let pin_client = HttpClient::new(HttpClientConfig {
        pin_store: Some(Arc::clone(&pins) as Arc<dyn TofuPinStore>),
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let (expired_acceptor, expired_fp) =
        generate_expired_cert_acceptor(vec!["127.0.0.1".to_owned()]);
    let expired_addr = spawn_rotatable_tls_server(
        &pin_client.runtime_handle(),
        Arc::new(Mutex::new(expired_acceptor)),
    );
    let expired_authority = canonical_host_port("127.0.0.1", expired_addr.port());
    pins.save_pin(&expired_authority, &expired_fp, 1_000)
        .unwrap();
    let expired_url =
        Url::parse(&format!("https://127.0.0.1:{}/ping", expired_addr.port())).unwrap();
    let err_expired = pin_client
        .send_blocking(get(&expired_url))
        .expect_err("expired cert must never pass TOFU");
    assert_eq!(err_expired.code, failures::TLS_FAILED);
    assert!(err_expired.tls_mismatch.is_none());
}

/// An IPv4 address outside the default `timbre init` SANs that this host can
/// listen on. Linux and Windows route all of 127/8 to loopback, but macOS only
/// configures 127.0.0.1 on lo0, so there the host's outbound interface address
/// stands in - the address a real LAN client would dial.
fn lan_ip_outside_default_sans() -> Option<IpAddr> {
    let bindable = |ip: IpAddr| std::net::TcpListener::bind((ip, 0)).is_ok();
    let alias = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
    if bindable(alias) {
        return Some(alias);
    }
    // UDP connect only selects a route; nothing is sent to TEST-NET-1.
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified() && bindable(ip)).then_some(ip)
}

#[test]
fn lan_ip_not_in_default_self_signed_sans_prompts_tofu_and_accepts_when_pinned() {
    // Mirrors default `timbre init` cert (SANs: localhost, 127.0.0.1) accessed via another LAN IP.
    let pins = Arc::new(MemoryPinStore::default());
    let client = HttpClient::new(HttpClientConfig {
        pin_store: Some(Arc::clone(&pins) as Arc<dyn TofuPinStore>),
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let Some(host_ip) = lan_ip_outside_default_sans() else {
        eprintln!("SKIPPED: no bindable IPv4 address outside 127.0.0.1 on this host");
        return;
    };
    let (lan_acceptor, lan_fp) =
        generate_cert_acceptor_for(vec!["localhost".to_owned(), "127.0.0.1".to_owned()]);
    let lan_addr = spawn_rotatable_tls_server_on(
        &client.runtime_handle(),
        (host_ip, 0).into(),
        Arc::new(Mutex::new(lan_acceptor)),
    );
    let url = Url::parse(&format!("https://{host_ip}:{}/ping", lan_addr.port())).unwrap();
    let authority = canonical_host_port(&host_ip.to_string(), lan_addr.port());

    let err = client
        .send_blocking(get(&url))
        .expect_err("unpinned LAN IP must surface TlsPinMismatch prompt");
    assert_eq!(err.code, failures::TLS_PIN_MISMATCH);
    assert_eq!(err.recovery, RecoveryKind::TlsPinMismatch);
    assert_eq!(err.tls_mismatch.as_ref().unwrap().observed_sha256, lan_fp);

    pins.save_pin(&authority, &lan_fp, 1_000).unwrap();
    let ok = client
        .send_blocking(get(&url))
        .expect("pinned LAN IP cert succeeds despite SAN omission");
    assert_eq!(ok.status, 200);
    assert_eq!(ok.body.as_ref(), b"hello-tofu");
}

#[test]
fn supports_bracketed_ipv6_https_with_tofu_pinning() {
    let pins = Arc::new(MemoryPinStore::default());
    let client = HttpClient::new(HttpClientConfig {
        pin_store: Some(Arc::clone(&pins) as Arc<dyn TofuPinStore>),
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let (v6_acceptor, v6_fp) = generate_cert_acceptor_for(vec!["::1".to_owned()]);
    let v6_addr = spawn_rotatable_tls_server_on(
        &client.runtime_handle(),
        (Ipv6Addr::LOCALHOST, 0).into(),
        Arc::new(Mutex::new(v6_acceptor)),
    );
    let url = Url::parse(&format!("https://[::1]:{}/ping", v6_addr.port())).unwrap();
    let authority = canonical_host_port("[::1]", v6_addr.port());
    assert_eq!(authority, format!("[::1]:{}", v6_addr.port()));

    let err = client
        .send_blocking(get(&url))
        .expect_err("unpinned IPv6 cert returns TlsPinMismatch");
    assert_eq!(err.code, failures::TLS_PIN_MISMATCH);
    assert_eq!(err.tls_mismatch.as_ref().unwrap().observed_sha256, v6_fp);

    pins.save_pin(&authority, &v6_fp, 1_000).unwrap();
    let resp = client
        .send_blocking(get(&url))
        .expect("pinned IPv6 cert succeeds");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body.as_ref(), b"hello-tofu");
}
