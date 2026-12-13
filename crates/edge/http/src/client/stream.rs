//! Incremental HTTP response body streaming with per-chunk idle timeout and cancellation.

use super::pool::H1Lease;
use super::wire::{build_hyper_request, map_hyper_err, resolve_target};
use super::{HttpClient, HttpRequest, HttpResponse, HttpTransport};
use crate::events::failures;
use http::{HeaderMap, Method};
use http_body_util::BodyExt;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use tokio::runtime::{Handle, RuntimeFlavor};

/// Default per-chunk idle timeout for incremental audio streaming.
pub const DEFAULT_STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(15);

/// Consumer receiving incremental body chunks from [`HttpClient::open_stream_blocking`].
pub trait StreamConsumer: Send + 'static {
    /// Deliver one decoded HTTP body chunk; return `false` to abort the stream immediately.
    fn on_chunk(&mut self, chunk: &[u8]) -> bool;
    /// Called once when the HTTP body reaches clean EOF.
    fn on_eof(&mut self);
    /// Called once if the HTTP stream fails or hits the per-chunk idle timeout.
    fn on_error(&mut self, message: String);
}

/// Immediate header-level outcome from [`HttpClient::open_stream_blocking`].
#[derive(Debug)]
pub enum StreamResponse {
    /// Non-2xx response whose bounded error body was collected for classification.
    Error(HttpResponse),
    /// 2xx response headers arrived; background pump is now delivering chunks.
    Opened {
        /// HTTP status code (`200..300`).
        status: u16,
        /// Response headers.
        headers: HeaderMap,
    },
}

impl StreamResponse {
    /// Look up the first UTF-8 response header matching `name` case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        let headers = match self {
            Self::Error(resp) => &resp.headers,
            Self::Opened { headers, .. } => headers,
        };
        headers.get(name).and_then(|v| v.to_str().ok())
    }
}

impl HttpClient {
    /// Open an HTTP request, wait ONLY for status and headers (within
    /// `request.timeout`), then pump body chunks incrementally into `consumer`
    /// with per-chunk `idle_timeout` and prompt cancellation via `is_cancelled`.
    ///
    /// Non-2xx responses collect up to 64 KiB of error body and return
    /// [`StreamResponse::Error`] without invoking `consumer`.
    ///
    /// # Errors
    /// Returns `http.cancelled` if cancelled before headers arrive, or a
    /// classified network/TLS/timeout failure.
    pub fn open_stream_blocking(
        &self,
        request: HttpRequest,
        idle_timeout: Duration,
        is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
        consumer: Box<dyn StreamConsumer>,
    ) -> Fallible<StreamResponse> {
        let transport = Arc::clone(&self.transport);
        let fut = async move {
            open_stream_async(transport, request, idle_timeout, is_cancelled, consumer).await
        };
        if let Ok(current) = Handle::try_current() {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.runtime_handle.spawn(async move {
                let _ = tx.send(fut.await);
            });
            let recv_res = match current.runtime_flavor() {
                RuntimeFlavor::MultiThread => tokio::task::block_in_place(|| rx.recv()),
                _ => rx.recv(),
            };
            recv_res.map_err(|_| {
                Box::new(ClientFailure::new(
                    failures::RUNTIME_FAILED,
                    RecoveryKind::Internal,
                    "HTTP streaming worker exited before answering.",
                ))
            })?
        } else {
            self.runtime_handle.block_on(fut)
        }
    }
}

async fn wait_cancelled(check: Arc<dyn Fn() -> bool + Send + Sync>) {
    loop {
        if check() {
            return;
        }
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
}

async fn open_stream_async(
    transport: Arc<HttpTransport>,
    request: HttpRequest,
    idle_timeout: Duration,
    is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    consumer: Box<dyn StreamConsumer>,
) -> Fallible<StreamResponse> {
    if is_cancelled() {
        return Err(cancelled_failure());
    }
    let header_timeout = request.timeout.unwrap_or(transport.config.request_timeout);
    let target = resolve_target(&transport.proxy, &request)?;
    let idempotent = matches!(request.method, Method::GET | Method::HEAD);
    let cancel_check = Arc::clone(&is_cancelled);

    let dispatch_fut = tokio::time::timeout(
        header_timeout,
        transport
            .pool
            .dispatch_raw(target.key, target.proxy.as_ref(), idempotent, || {
                build_hyper_request(
                    &request,
                    &target.host,
                    target.port,
                    target.is_https,
                    target.absolute_uri,
                )
            }),
    );
    let dispatched = tokio::select! {
        biased;
        () = wait_cancelled(cancel_check) => return Err(cancelled_failure()),
        res = dispatch_fut => res.map_err(|_| timeout_failure())??,
    };

    let status = dispatched.response.status().as_u16();
    let headers = dispatched.response.headers().clone();
    if !(200..300).contains(&status) {
        let (err_body, complete) = tokio::time::timeout(
            header_timeout,
            collect_error_body(dispatched.response.into_body()),
        )
        .await
        .map_err(|_| timeout_failure())??;
        // A truncated body leaves unread bytes on the HTTP/1.1 connection.
        if let Some(lease) = dispatched.h1_lease.filter(|_| complete) {
            transport.pool.return_h1_lease(lease);
        }
        return Ok(StreamResponse::Error(HttpResponse {
            status,
            headers,
            body: err_body,
        }));
    }

    let body = dispatched.response.into_body();
    let h1_lease = dispatched.h1_lease;
    tokio::spawn(async move {
        pump_body(
            transport,
            body,
            h1_lease,
            idle_timeout,
            is_cancelled,
            consumer,
        )
        .await;
    });
    Ok(StreamResponse::Opened { status, headers })
}

async fn pump_body(
    transport: Arc<HttpTransport>,
    mut body: hyper::body::Incoming,
    h1_lease: Option<H1Lease>,
    idle_timeout: Duration,
    is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    mut consumer: Box<dyn StreamConsumer>,
) {
    loop {
        if is_cancelled() {
            return;
        }
        let next_frame = tokio::select! {
            biased;
            () = wait_cancelled(Arc::clone(&is_cancelled)) => return,
            res = tokio::time::timeout(idle_timeout, body.frame()) => res,
        };
        match next_frame {
            Err(_) => {
                consumer.on_error("HTTP audio stream timed out waiting for data.".to_owned());
                return;
            }
            Ok(None) => {
                consumer.on_eof();
                if let Some(lease) = h1_lease {
                    transport.pool.return_h1_lease(lease);
                }
                return;
            }
            Ok(Some(Err(err))) => {
                let failure = map_hyper_err(&err);
                consumer.on_error(failure.public_message);
                return;
            }
            Ok(Some(Ok(frame))) => {
                if let Some(chunk) = frame.data_ref()
                    && !chunk.is_empty()
                {
                    let keep_going = tokio::task::block_in_place(|| consumer.on_chunk(chunk));
                    if !keep_going {
                        return;
                    }
                }
            }
        }
    }
}

fn cancelled_failure() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        failures::CANCELLED,
        RecoveryKind::Internal,
        "HTTP request cancelled.",
    ))
}

fn timeout_failure() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        failures::REQUEST_TIMEOUT,
        RecoveryKind::ServerUnreachable,
        "HTTP request timed out.",
    ))
}

/// Collects at most [`MAX_ERROR_BODY_BYTES`] of an error body; an error page
/// from a proxy may be larger, and its status still has to reach the caller.
async fn collect_error_body(mut body: hyper::body::Incoming) -> Fallible<(bytes::Bytes, bool)> {
    let mut buf = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|err| map_hyper_err(&err))?;
        if let Some(chunk) = frame.data_ref() {
            let room = MAX_ERROR_BODY_BYTES.saturating_sub(buf.len());
            buf.extend_from_slice(chunk.get(..room.min(chunk.len())).unwrap_or_default());
            if chunk.len() > room {
                return Ok((bytes::Bytes::from(buf), false));
            }
        }
    }
    Ok((bytes::Bytes::from(buf), true))
}
