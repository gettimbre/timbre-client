//! Regression test for HTTPS connections negotiating ALPN `h2` with keepalive
//! timers enabled on `hyper::client::conn::http2::Builder`.

use bytes::Bytes;
use http::{Method, Response};
use http_body_util::Full;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rcgen::generate_simple_self_signed;
use rustls::ServerConfig;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use timbre_client_kernel::{Fallible, TofuPinStore};
use timbre_edge_http::{
    HttpClient, HttpClientConfig, HttpRequest, canonical_host_port, sha256_hex,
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

#[test]
fn https_alpn_h2_handshake_and_pooled_requests_succeed_with_keepalive_timer() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();

    let certified = generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
    let cert_der: CertificateDer<'static> = certified.cert.der().clone();
    let fingerprint = sha256_hex(cert_der.as_ref());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        certified.signing_key.serialize_der(),
    ));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut server_cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .unwrap();
    server_cfg.alpn_protocols = vec![b"h2".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(server_cfg));

    let addr = rt.block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let svc = service_fn(|_req| async {
                        Ok::<_, std::convert::Infallible>(Response::new(Full::new(
                            Bytes::from_static(b"hello-h2"),
                        )))
                    });
                    let _ = http2::Builder::new(TokioExecutor::new())
                        .timer(TokioTimer::new())
                        .serve_connection(TokioIo::new(tls), svc)
                        .await;
                });
            }
        });
        addr
    });

    let pins = Arc::new(MemoryPinStore::default());
    pins.save_pin(
        &canonical_host_port("127.0.0.1", addr.port()),
        &fingerprint,
        1,
    )
    .unwrap();
    let client = HttpClient::new(HttpClientConfig {
        pin_store: Some(pins),
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();

    let url = Url::parse(&format!(
        "https://127.0.0.1:{}/api/v1/capabilities",
        addr.port()
    ))
    .unwrap();
    for _ in 0..3 {
        let resp = client
            .send_blocking(HttpRequest {
                method: Method::GET,
                url: url.clone(),
                headers: Vec::new(),
                body: Bytes::new(),
                timeout: Some(Duration::from_secs(5)),
                max_body_bytes: None,
            })
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body.as_ref(), b"hello-h2");
    }
}
