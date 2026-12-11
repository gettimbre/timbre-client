//! Loopback hyper server recording every request, shared by the provider API tests.

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{AuthCredential, Secret};
use timbre_edge_http::{HttpClient, HttpClientConfig};
use tokio::net::TcpListener;

#[derive(Clone)]
pub(crate) struct Recorded {
    pub(crate) method: String,
    pub(crate) path_and_query: String,
    pub(crate) content_type: Option<String>,
    pub(crate) body: String,
}

pub(crate) type Log = Arc<Mutex<Vec<Recorded>>>;
pub(crate) type Route = fn(&str, &str) -> Response<Full<Bytes>>;

pub(crate) fn json(status: StatusCode, body: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

pub(crate) fn empty(status: StatusCode, headers: &[(&str, &str)]) -> Response<Full<Bytes>> {
    let mut b = Response::builder().status(status);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(Full::new(Bytes::new()))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

pub(crate) fn not_found() -> Response<Full<Bytes>> {
    json(
        StatusCode::NOT_FOUND,
        r#"{"error":{"code":"api.not_found","message":"unknown route"}}"#.to_owned(),
    )
}

async fn handle(req: hyper::Request<Incoming>, log: Log, route: Route) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let path_and_query = req
        .uri()
        .path_and_query()
        .map_or_else(|| path.clone(), ToString::to_string);
    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = req.collect().await.map_or_else(
        |_| String::new(),
        |b| String::from_utf8_lossy(&b.to_bytes()).into_owned(),
    );
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Recorded {
            method: method.clone(),
            path_and_query,
            content_type,
            body,
        });
    route(&method, &path)
}

pub(crate) fn serve(route: Route) -> (TimbreApiBackend, Log) {
    let Ok(client) = HttpClient::new(HttpClientConfig::default()) else {
        unreachable!("http client must build");
    };
    let http = Arc::new(client);
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let server_log = Arc::clone(&log);
    let addr =
        http.runtime_handle().block_on(async move {
            let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
                unreachable!("loopback bind must succeed");
            };
            let Ok(addr) = listener.local_addr() else {
                unreachable!("bound listener has an address");
            };
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let log = Arc::clone(&server_log);
                    tokio::spawn(async move {
                        let svc = service_fn(move |req| {
                            let log = Arc::clone(&log);
                            async move {
                                Ok::<_, std::convert::Infallible>(handle(req, log, route).await)
                            }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            });
            addr
        });
    let Ok(backend) = TimbreApiBackend::new(
        http,
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{}", addr.port()),
            AuthCredential::ApiKey(Secret::new("k_1".to_owned())),
        ),
    ) else {
        unreachable!("loopback base url is valid");
    };
    (backend, log)
}

pub(crate) fn recorded(log: &Log) -> Vec<Recorded> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn find(log: &Log, method: &str, prefix: &str) -> Option<Recorded> {
    recorded(log)
        .into_iter()
        .find(|r| r.method == method && r.path_and_query.starts_with(prefix))
}
