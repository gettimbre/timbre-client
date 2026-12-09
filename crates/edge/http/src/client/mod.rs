//! HTTP/1.1 + HTTP/2 client with connection pooling, H2 PING keepalive,
//! OS proxy support, secret header redaction, and explicit connection resets.

mod pool;
mod wire;

pub use wire::{is_sensitive_header, redact_headers_for_log};

use crate::events::{failures, log_events};
use crate::proxy::ProxyConfig;
use crate::tls::TlsContext;
use bytes::Bytes;
use http::{HeaderMap, Method};
use pool::{ConnectionPool, PoolKey};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, NoopLogger, RecoveryKind, TofuPinStore,
};
use tokio::runtime::{Builder as RuntimeBuilder, Handle, Runtime, RuntimeFlavor};
use url::Url;

/// Default maximum JSON/API response body size (`32 MiB`).
pub const DEFAULT_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
/// Default TCP + TLS connect timeout.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default request/response timeout.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// HTTP/2 `PING` keepalive interval.
pub const DEFAULT_H2_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
/// HTTP/2 `PING` keepalive acknowledgement timeout.
pub const DEFAULT_H2_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(15);

/// Configuration for [`HttpClient`].
#[derive(Clone)]
pub struct HttpClientConfig {
    /// TCP + TLS dial timeout.
    pub connect_timeout: Duration,
    /// Default request timeout.
    pub request_timeout: Duration,
    /// Default response body ceiling in bytes.
    pub max_body_bytes: usize,
    /// Optional TOFU pin store for self-signed LAN certificates.
    pub pin_store: Option<Arc<dyn TofuPinStore>>,
    /// Structured logger sink (never logs secret headers).
    pub logger: Arc<dyn Logger>,
    /// Whether to consult `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` environment variables.
    pub respect_env_proxy: bool,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            pin_store: None,
            logger: Arc::new(NoopLogger),
            respect_env_proxy: true,
        }
    }
}

/// Outbound HTTP request descriptor.
#[derive(Clone, Debug)]
pub struct HttpRequest {
    /// HTTP verb.
    pub method: Method,
    /// Full target URL (`http://...` or `https://...`).
    pub url: Url,
    /// Request headers (sensitive values are redacted in logs).
    pub headers: Vec<(String, String)>,
    /// Optional request body bytes.
    pub body: Bytes,
    /// Optional per-request timeout overriding [`HttpClientConfig::request_timeout`].
    pub timeout: Option<Duration>,
    /// Optional per-request body byte cap overriding [`HttpClientConfig::max_body_bytes`].
    pub max_body_bytes: Option<usize>,
}

/// Completed HTTP response with buffered body bytes.
#[derive(Clone, Debug)]
pub struct HttpResponse {
    /// HTTP status code (`200`, `206`, `304`, `401`, ...).
    pub status: u16,
    /// Response headers.
    pub headers: HeaderMap,
    /// Response body bytes.
    pub body: Bytes,
}

impl HttpResponse {
    /// Look up the first UTF-8 response header matching `name` case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

struct HttpTransport {
    config: HttpClientConfig,
    proxy: ProxyConfig,
    pool: ConnectionPool,
}

impl HttpTransport {
    async fn send_async_cancelable(
        &self,
        request: HttpRequest,
        is_cancelled: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    ) -> Fallible<HttpResponse> {
        let Some(check) = is_cancelled else {
            return self.send_async(request).await;
        };
        if check() {
            return Err(Box::new(ClientFailure::new(
                failures::CANCELLED,
                RecoveryKind::Internal,
                "HTTP request cancelled.",
            )));
        }
        let cancel_fut = async move {
            loop {
                if check() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        };
        tokio::select! {
            biased;
            () = cancel_fut => Err(Box::new(ClientFailure::new(
                failures::CANCELLED,
                RecoveryKind::Internal,
                "HTTP request cancelled.",
            ))),
            res = self.send_async(request) => res,
        }
    }

    async fn send_async(&self, request: HttpRequest) -> Fallible<HttpResponse> {
        let timeout = request.timeout.unwrap_or(self.config.request_timeout);
        let max_bytes = request.max_body_bytes.unwrap_or(self.config.max_body_bytes);
        let started = Instant::now();
        let method_text = request.method.as_str().to_owned();
        let safe_target = format!(
            "{}://{}{}",
            request.url.scheme(),
            request.url.host_str().unwrap_or(""),
            request.url.path()
        );

        let result = tokio::time::timeout(timeout, self.send_inner(request, max_bytes))
            .await
            .map_err(|_| {
                Box::new(ClientFailure::new(
                    failures::REQUEST_TIMEOUT,
                    RecoveryKind::ServerUnreachable,
                    "HTTP request timed out.",
                ))
            })?;

        if let Ok(resp) = &result
            && self
                .config
                .logger
                .enabled(Level::Debug, log_events::REQUEST_SENT)
        {
            self.config.logger.emit(
                Level::Debug,
                log_events::REQUEST_SENT,
                &[
                    ("method", method_text.as_str().log_value()),
                    ("target", safe_target.as_str().log_value()),
                    ("status", resp.status.log_value()),
                    ("bytes", resp.body.len().log_value()),
                    ("elapsed_ms", started.elapsed().log_value()),
                ],
            );
        }
        result
    }

    async fn send_inner(&self, req: HttpRequest, max_bytes: usize) -> Fallible<HttpResponse> {
        let is_https = match req.url.scheme() {
            "https" => true,
            "http" => false,
            _ => {
                return Err(Box::new(ClientFailure::new(
                    failures::INVALID_URL,
                    RecoveryKind::Internal,
                    "Unsupported URL scheme; expected http or https.",
                )));
            }
        };
        let host = req
            .url
            .host_str()
            .ok_or_else(|| {
                Box::new(ClientFailure::new(
                    failures::INVALID_URL,
                    RecoveryKind::Internal,
                    "URL is missing a host.",
                ))
            })?
            .to_owned();
        let port = req
            .url
            .port_or_known_default()
            .unwrap_or(if is_https { 443 } else { 80 });
        let proxy = self.proxy.proxy_for(is_https, &host, port)?.cloned();
        let key = PoolKey {
            is_https,
            host: host.to_ascii_lowercase(),
            port,
            proxy_target: proxy.as_ref().map(|u| u.as_str().to_owned()),
        };

        let absolute_uri = !is_https && proxy.is_some();
        let idempotent = matches!(req.method, Method::GET | Method::HEAD);
        self.pool
            .dispatch_and_collect(
                key,
                proxy.as_ref(),
                idempotent,
                || wire::build_hyper_request(&req, &host, port, is_https, absolute_uri),
                max_bytes,
            )
            .await
    }
}

/// Persistent HTTP/1.1 + HTTP/2 client with PQ-TLS/TOFU, OS proxy, keepalive,
/// and sleep/wake connection reset.
pub struct HttpClient {
    runtime: Option<Runtime>,
    runtime_handle: Handle,
    transport: Arc<HttpTransport>,
}

impl Drop for HttpClient {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            if Handle::try_current().is_ok() {
                // Dropping a Tokio runtime synchronously inside an async runtime panics.
                rt.shutdown_background();
            } else {
                drop(rt);
            }
        }
    }
}

impl HttpClient {
    /// Build a new [`HttpClient`] backed by a dedicated multi-threaded Tokio runtime.
    ///
    /// # Errors
    /// Returns a failure if the OS TLS verifier or Tokio runtime fails to initialize.
    pub fn new(config: HttpClientConfig) -> Fallible<Self> {
        let tls = Arc::new(TlsContext::new(
            config.pin_store.clone(),
            Arc::clone(&config.logger),
        )?);
        let runtime = RuntimeBuilder::new_multi_thread()
            .worker_threads(2)
            .thread_name("timbre-http")
            .enable_all()
            .build()
            .map_err(|err| {
                Box::new(
                    ClientFailure::new(
                        failures::RUNTIME_FAILED,
                        RecoveryKind::Internal,
                        "Failed to start HTTP runtime.",
                    )
                    .with_detail(err.to_string()),
                )
            })?;
        let runtime_handle = runtime.handle().clone();
        let proxy = if config.respect_env_proxy {
            ProxyConfig::from_env()
        } else {
            ProxyConfig::default()
        };
        let pool = ConnectionPool::new(tls, config.connect_timeout);
        let transport = Arc::new(HttpTransport {
            config,
            proxy,
            pool,
        });
        Ok(Self {
            runtime: Some(runtime),
            runtime_handle,
            transport,
        })
    }

    /// Borrow the underlying Tokio runtime handle for async helpers (e.g. prefetcher/limiter).
    pub fn runtime_handle(&self) -> Handle {
        self.runtime_handle.clone()
    }

    /// Drop all pooled HTTP/1.1 and HTTP/2 connections (call on sleep/wake or network switch).
    pub fn reset_connections(&self) {
        let (epoch, dropped) = self.transport.pool.reset();
        if self
            .transport
            .config
            .logger
            .enabled(Level::Info, log_events::CONNECTIONS_RESET)
        {
            self.transport.config.logger.emit(
                Level::Info,
                log_events::CONNECTIONS_RESET,
                &[
                    ("epoch", epoch.log_value()),
                    ("dropped_hosts", dropped.log_value()),
                ],
            );
        }
    }

    /// Execute an HTTP request synchronously from any thread (including inside another Tokio runtime).
    ///
    /// # Errors
    /// Returns a classified failure on network, timeout, TLS/TOFU, proxy, or body-cap errors.
    pub fn send_blocking(&self, request: HttpRequest) -> Fallible<HttpResponse> {
        self.send_blocking_inner(request, None)
    }

    /// Execute an HTTP request synchronously while polling `is_cancelled` so callers
    /// (such as audio seek/stop transitions) can abort stalled transfers promptly.
    ///
    /// # Errors
    /// Returns `http.cancelled` if `is_cancelled` fires, or a classified network/timeout error.
    pub fn send_blocking_cancelable(
        &self,
        request: HttpRequest,
        is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Fallible<HttpResponse> {
        self.send_blocking_inner(request, Some(is_cancelled))
    }

    fn send_blocking_inner(
        &self,
        request: HttpRequest,
        is_cancelled: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    ) -> Fallible<HttpResponse> {
        if let Ok(current) = Handle::try_current() {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let transport = Arc::clone(&self.transport);
            self.runtime_handle.spawn(async move {
                let _ = tx.send(transport.send_async_cancelable(request, is_cancelled).await);
            });
            let recv_res = match current.runtime_flavor() {
                RuntimeFlavor::MultiThread => tokio::task::block_in_place(|| rx.recv()),
                _ => rx.recv(),
            };
            recv_res.map_err(|_| {
                Box::new(ClientFailure::new(
                    failures::RUNTIME_FAILED,
                    RecoveryKind::Internal,
                    "HTTP worker task exited before answering.",
                ))
            })?
        } else {
            self.runtime_handle
                .block_on(self.transport.send_async_cancelable(request, is_cancelled))
        }
    }

    /// Execute an HTTP request asynchronously.
    ///
    /// # Errors
    /// Returns a classified failure on network, timeout, TLS/TOFU, proxy, or body-cap errors.
    pub async fn send_async(&self, request: HttpRequest) -> Fallible<HttpResponse> {
        self.transport.send_async(request).await
    }
}
