//! Behavioral tests for `HttpClient::open_stream_blocking` incremental streaming,
//! non-2xx error collection, mid-stream cancellation, and per-chunk idle timeout.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test server and assertions"
)]

use bytes::Bytes;
use http::{Method, Response, StatusCode};
use hyper::body::{Body, Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use timbre_edge_http::{HttpClient, HttpClientConfig, HttpRequest, StreamConsumer, StreamResponse};
use tokio::net::TcpListener;
use tokio::sync::mpsc as tokio_mpsc;
use url::Url;

struct ChannelBody {
    rx: tokio_mpsc::Receiver<Bytes>,
}

impl Body for ChannelBody {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

fn body_from_bytes(bytes: &'static [u8]) -> ChannelBody {
    let (tx, rx) = tokio_mpsc::channel(4);
    let _ = tx.try_send(Bytes::from_static(bytes));
    ChannelBody { rx }
}

fn spawn_stream_server(rt: &tokio::runtime::Handle) -> SocketAddr {
    rt.block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let svc = service_fn(|req: hyper::Request<Incoming>| async move {
                        Ok::<_, std::convert::Infallible>(route(&req))
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(tcp), svc)
                        .await;
                });
            }
        });
        addr
    })
}

static LARGE_ERROR_PAGE: [u8; 200 * 1024] = [b'x'; 200 * 1024];

fn route(req: &hyper::Request<Incoming>) -> Response<ChannelBody> {
    match req.uri().path() {
        "/chunks" => {
            let (tx, rx) = tokio_mpsc::channel(4);
            tokio::spawn(async move {
                let _ = tx.send(Bytes::from_static(b"chunk-1:")).await;
                tokio::time::sleep(Duration::from_millis(40)).await;
                let _ = tx.send(Bytes::from_static(b"chunk-2")).await;
            });
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "audio/webm")
                .header("x-timbre-start-ms", "12000")
                .body(ChannelBody { rx })
                .unwrap()
        }
        "/stall" => {
            let (tx, rx) = tokio_mpsc::channel(4);
            tokio::spawn(async move {
                let _ = tx.send(Bytes::from_static(b"first-bytes")).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
                drop(tx);
            });
            Response::builder()
                .status(StatusCode::OK)
                .body(ChannelBody { rx })
                .unwrap()
        }
        "/drm" => Response::builder()
            .status(StatusCode::CONFLICT)
            .header("content-type", "application/json")
            .body(body_from_bytes(
                br#"{"error":{"code":"stream.client_drm","message":"drm"}}"#,
            ))
            .unwrap(),
        "/proxy-401" => Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .header("content-type", "text/html")
            .body(body_from_bytes(&LARGE_ERROR_PAGE))
            .unwrap(),
        _ => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(body_from_bytes(b""))
            .unwrap(),
    }
}

struct RecordingConsumer {
    tx: mpsc::Sender<Result<Vec<u8>, String>>,
    eof: Arc<AtomicBool>,
}

impl StreamConsumer for RecordingConsumer {
    fn on_chunk(&mut self, chunk: &[u8]) -> bool {
        let _ = self.tx.send(Ok(chunk.to_vec()));
        true
    }

    fn on_eof(&mut self) {
        self.eof.store(true, Ordering::Release);
        let _ = self.tx.send(Ok(Vec::new()));
    }

    fn on_error(&mut self, message: String) {
        let _ = self.tx.send(Err(message));
    }
}

struct UnusedConsumer(Arc<Mutex<bool>>);

impl StreamConsumer for UnusedConsumer {
    fn on_chunk(&mut self, _: &[u8]) -> bool {
        *self.0.lock().unwrap() = true;
        false
    }

    fn on_eof(&mut self) {
        *self.0.lock().unwrap() = true;
    }

    fn on_error(&mut self, _: String) {
        *self.0.lock().unwrap() = true;
    }
}

fn req(url: &str) -> HttpRequest {
    HttpRequest {
        method: Method::GET,
        url: Url::parse(url).unwrap(),
        headers: Vec::new(),
        body: Bytes::new(),
        timeout: Some(Duration::from_secs(5)),
        max_body_bytes: None,
    }
}

#[test]
fn incremental_stream_delivers_chunks_and_collects_non_2xx_errors() {
    let client = HttpClient::new(HttpClientConfig::default()).unwrap();
    let addr = spawn_stream_server(&client.runtime_handle());

    let (tx, rx) = mpsc::channel();
    let eof = Arc::new(AtomicBool::new(false));
    let opened = client
        .open_stream_blocking(
            req(&format!("http://{addr}/chunks")),
            Duration::from_secs(5),
            Arc::new(|| false),
            Box::new(RecordingConsumer {
                tx,
                eof: Arc::clone(&eof),
            }),
        )
        .unwrap();
    assert_eq!(opened.header("x-timbre-start-ms"), Some("12000"));
    let mut collected = Vec::new();
    while let Ok(Ok(part)) = rx.recv_timeout(Duration::from_secs(2)) {
        if part.is_empty() {
            break;
        }
        collected.extend_from_slice(&part);
    }
    assert_eq!(collected, b"chunk-1:chunk-2");
    assert!(eof.load(Ordering::Acquire));

    let called = Arc::new(Mutex::new(false));
    let err_resp = client
        .open_stream_blocking(
            req(&format!("http://{addr}/drm")),
            Duration::from_secs(5),
            Arc::new(|| false),
            Box::new(UnusedConsumer(Arc::clone(&called))),
        )
        .unwrap();
    match err_resp {
        StreamResponse::Error(resp) => {
            assert_eq!(resp.status, 409);
            assert!(String::from_utf8_lossy(&resp.body).contains("stream.client_drm"));
        }
        StreamResponse::Opened { .. } => panic!("409 must return StreamResponse::Error"),
    }
    assert!(!*called.lock().unwrap());
}

#[test]
fn incremental_stream_enforces_idle_timeout_and_mid_stream_cancellation() {
    let client = HttpClient::new(HttpClientConfig::default()).unwrap();
    let addr = spawn_stream_server(&client.runtime_handle());

    let (tx2, rx2) = mpsc::channel();
    let _ = client
        .open_stream_blocking(
            req(&format!("http://{addr}/stall")),
            Duration::from_millis(120),
            Arc::new(|| false),
            Box::new(RecordingConsumer {
                tx: tx2,
                eof: Arc::new(AtomicBool::new(false)),
            }),
        )
        .unwrap();
    let first = rx2.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
    assert_eq!(first, b"first-bytes");
    let started = Instant::now();
    let timed_out = rx2.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(timed_out.is_err(), "expected idle timeout error");
    assert!(started.elapsed() < Duration::from_secs(1));

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_chk = Arc::clone(&cancel);
    let (tx3, rx3) = mpsc::channel();
    let _ = client
        .open_stream_blocking(
            req(&format!("http://{addr}/stall")),
            Duration::from_secs(5),
            Arc::new(move || cancel_chk.load(Ordering::Acquire)),
            Box::new(RecordingConsumer {
                tx: tx3,
                eof: Arc::new(AtomicBool::new(false)),
            }),
        )
        .unwrap();
    let _ = rx3.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        rx3.recv_timeout(Duration::from_secs(1)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn oversized_error_body_keeps_the_status() {
    let client = HttpClient::new(HttpClientConfig::default()).unwrap();
    let addr = spawn_stream_server(&client.runtime_handle());
    let called = Arc::new(Mutex::new(false));
    let resp = client
        .open_stream_blocking(
            req(&format!("http://{addr}/proxy-401")),
            Duration::from_secs(5),
            Arc::new(|| false),
            Box::new(UnusedConsumer(Arc::clone(&called))),
        )
        .unwrap();
    match resp {
        StreamResponse::Error(resp) => {
            assert_eq!(resp.status, 401);
            assert!(!resp.body.is_empty() && resp.body.len() <= 64 * 1024);
        }
        StreamResponse::Opened { .. } => panic!("401 must return StreamResponse::Error"),
    }
    assert!(!*called.lock().unwrap());
}
