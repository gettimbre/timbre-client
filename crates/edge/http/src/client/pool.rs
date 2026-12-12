//! Per-authority HTTP/1.1 + HTTP/2 connection pool with H2 PING keepalive and epoch reset.

use super::wire::{collect_capped_body, map_hyper_err};
use super::{DEFAULT_H2_KEEPALIVE_INTERVAL, DEFAULT_H2_KEEPALIVE_TIMEOUT, HttpResponse};
use crate::events::failures;
use crate::proxy::{connect_via_http_tunnel, format_socket_addr};
use crate::tls::TlsContext;
use bytes::Bytes;
use http::Request;
use http_body_util::Full;
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use tokio::net::TcpStream;
use url::Url;

const MAX_IDLE_H1_PER_HOST: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct PoolKey {
    pub(super) is_https: bool,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) proxy_target: Option<String>,
}

enum PoolEntry {
    H2(http2::SendRequest<Full<Bytes>>),
    H1(Vec<http1::SendRequest<Full<Bytes>>>),
}

enum DialedConn {
    H2(http2::SendRequest<Full<Bytes>>),
    H1(http1::SendRequest<Full<Bytes>>),
}

pub(super) struct H1Lease {
    key: PoolKey,
    epoch: u64,
    sender: http1::SendRequest<Full<Bytes>>,
}

pub(super) struct DispatchedResponse {
    pub(super) response: hyper::Response<hyper::body::Incoming>,
    pub(super) h1_lease: Option<H1Lease>,
}

pub(super) struct ConnectionPool {
    tls: Arc<TlsContext>,
    connect_timeout: Duration,
    entries: Mutex<HashMap<PoolKey, PoolEntry>>,
    epoch: AtomicU64,
}

impl ConnectionPool {
    pub(super) fn new(tls: Arc<TlsContext>, connect_timeout: Duration) -> Self {
        Self {
            tls,
            connect_timeout,
            entries: Mutex::new(HashMap::new()),
            epoch: AtomicU64::new(1),
        }
    }

    pub(super) fn reset(&self) -> (u64, usize) {
        let next_epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let dropped = {
            let mut guard = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let count = guard.len();
            guard.clear();
            count
        };
        (next_epoch, dropped)
    }

    pub(super) async fn dispatch_raw(
        &self,
        key: PoolKey,
        proxy: Option<&Url>,
        idempotent: bool,
        build_req: impl Fn() -> Fallible<Request<Full<Bytes>>>,
    ) -> Fallible<DispatchedResponse> {
        let epoch = self.epoch.load(Ordering::Acquire);
        if let Some(mut h2) = self.take_h2(&key)
            && h2.ready().await.is_ok()
        {
            match h2.send_request(build_req()?).await {
                Ok(response) => {
                    return Ok(DispatchedResponse {
                        response,
                        h1_lease: None,
                    });
                }
                Err(_) if idempotent => {
                    self.evict(&key);
                }
                Err(err) => return Err(map_hyper_err(&err)),
            }
        }
        if let Some(mut h1) = self.take_h1(&key)
            && h1.ready().await.is_ok()
        {
            match h1.send_request(build_req()?).await {
                Ok(response) => {
                    return Ok(DispatchedResponse {
                        response,
                        h1_lease: Some(H1Lease {
                            key,
                            epoch,
                            sender: h1,
                        }),
                    });
                }
                Err(_) if idempotent => {}
                Err(err) => return Err(map_hyper_err(&err)),
            }
        }

        let hyper_req = build_req()?;
        match self.dial(&key, proxy).await? {
            DialedConn::H2(mut h2) => {
                self.store_h2(key, epoch, h2.clone());
                h2.ready().await.map_err(|err| map_hyper_err(&err))?;
                let response = h2
                    .send_request(hyper_req)
                    .await
                    .map_err(|err| map_hyper_err(&err))?;
                Ok(DispatchedResponse {
                    response,
                    h1_lease: None,
                })
            }
            DialedConn::H1(mut h1) => {
                h1.ready().await.map_err(|err| map_hyper_err(&err))?;
                let response = h1
                    .send_request(hyper_req)
                    .await
                    .map_err(|err| map_hyper_err(&err))?;
                Ok(DispatchedResponse {
                    response,
                    h1_lease: Some(H1Lease {
                        key,
                        epoch,
                        sender: h1,
                    }),
                })
            }
        }
    }

    pub(super) fn return_h1_lease(&self, lease: H1Lease) {
        self.return_h1(lease.key, lease.epoch, lease.sender);
    }

    pub(super) async fn dispatch_and_collect(
        &self,
        key: PoolKey,
        proxy: Option<&Url>,
        idempotent: bool,
        build_req: impl Fn() -> Fallible<Request<Full<Bytes>>>,
        max_bytes: usize,
    ) -> Fallible<HttpResponse> {
        let dispatched = self.dispatch_raw(key, proxy, idempotent, build_req).await?;
        let collected = finish_response(dispatched.response, max_bytes).await?;
        if let Some(lease) = dispatched.h1_lease {
            // Return HTTP/1.1 connection only after the entire response body is drained.
            self.return_h1_lease(lease);
        }
        Ok(collected)
    }

    fn evict(&self, key: &PoolKey) {
        let mut guard = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        guard.remove(key);
    }

    fn take_h2(&self, key: &PoolKey) -> Option<http2::SendRequest<Full<Bytes>>> {
        let mut guard = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.get(key) {
            Some(PoolEntry::H2(sender)) if !sender.is_closed() => Some(sender.clone()),
            Some(PoolEntry::H2(_)) => {
                guard.remove(key);
                None
            }
            _ => None,
        }
    }

    fn take_h1(&self, key: &PoolKey) -> Option<http1::SendRequest<Full<Bytes>>> {
        let mut guard = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(PoolEntry::H1(list)) = guard.get_mut(key) {
            while let Some(sender) = list.pop() {
                if !sender.is_closed() {
                    return Some(sender);
                }
            }
        }
        None
    }

    fn store_h2(&self, key: PoolKey, epoch: u64, sender: http2::SendRequest<Full<Bytes>>) {
        if self.epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, PoolEntry::H2(sender));
    }

    fn return_h1(&self, key: PoolKey, epoch: u64, sender: http1::SendRequest<Full<Bytes>>) {
        if sender.is_closed() || self.epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        let mut guard = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                if let PoolEntry::H1(list) = slot.get_mut()
                    && list.len() < MAX_IDLE_H1_PER_HOST
                {
                    list.push(sender);
                }
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(PoolEntry::H1(vec![sender]));
            }
        }
    }

    async fn dial(&self, key: &PoolKey, proxy: Option<&Url>) -> Fallible<DialedConn> {
        if key.is_https {
            let tcp = match proxy {
                Some(proxy_url) => {
                    connect_via_http_tunnel(proxy_url, &key.host, key.port, self.connect_timeout)
                        .await?
                }
                None => dial_tcp(&key.host, key.port, self.connect_timeout).await?,
            };
            let tls_stream = tokio::time::timeout(
                self.connect_timeout,
                self.tls.connect(&key.host, key.port, tcp),
            )
            .await
            .map_err(|_| {
                Box::new(ClientFailure::new(
                    failures::REQUEST_TIMEOUT,
                    RecoveryKind::ServerUnreachable,
                    "Timed out during TLS handshake.",
                ))
            })??;
            if tls_stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice()) {
                let (sender, conn) = http2::Builder::new(TokioExecutor::new())
                    .timer(TokioTimer::new())
                    .keep_alive_interval(Some(DEFAULT_H2_KEEPALIVE_INTERVAL))
                    .keep_alive_timeout(DEFAULT_H2_KEEPALIVE_TIMEOUT)
                    .keep_alive_while_idle(true)
                    .handshake(TokioIo::new(tls_stream))
                    .await
                    .map_err(|err| map_hyper_err(&err))?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                Ok(DialedConn::H2(sender))
            } else {
                let (sender, conn) = http1::handshake(TokioIo::new(tls_stream))
                    .await
                    .map_err(|err| map_hyper_err(&err))?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                Ok(DialedConn::H1(sender))
            }
        } else {
            let (dial_host, dial_port) = match proxy {
                Some(proxy_url) => (
                    proxy_url.host_str().unwrap_or(&key.host),
                    proxy_url.port_or_known_default().unwrap_or(8080),
                ),
                None => (key.host.as_str(), key.port),
            };
            let tcp = dial_tcp(dial_host, dial_port, self.connect_timeout).await?;
            let (sender, conn) = http1::handshake(TokioIo::new(tcp))
                .await
                .map_err(|err| map_hyper_err(&err))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            Ok(DialedConn::H1(sender))
        }
    }
}

async fn finish_response(
    response: hyper::Response<hyper::body::Incoming>,
    max_bytes: usize,
) -> Fallible<HttpResponse> {
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = collect_capped_body(response.into_body(), max_bytes).await?;
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

async fn dial_tcp(host: &str, port: u16, timeout: Duration) -> Fallible<TcpStream> {
    let addr = format_socket_addr(host, port);
    let stream = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| {
            Box::new(ClientFailure::new(
                failures::REQUEST_TIMEOUT,
                RecoveryKind::ServerUnreachable,
                format!("Timed out connecting to {addr}."),
            ))
        })?
        .map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::CONNECT_FAILED,
                    RecoveryKind::ServerUnreachable,
                    format!("Could not connect to {addr}."),
                )
                .with_detail(err.to_string()),
            )
        })?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}
