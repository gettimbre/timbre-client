//! Abortable generation-aware audio chunk prefetcher with a bounded RAM ring.

mod range;

pub use range::{RangeOutcome, parse_content_range};

use crate::client::{HttpClient, HttpRequest};
use crate::events::{failures, log_events};
use bytes::Bytes;
use http::Method;
use range::parse_unsatisfiable_total;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, NoopLogger, RecoveryKind,
};
use tokio::sync::watch;
use url::Url;

/// Default bounded RAM chunk cache (`16 MiB`).
pub const DEFAULT_PREFETCH_RAM_BYTES: usize = 16 * 1024 * 1024;
/// Default byte-range request chunk size (`256 KiB`).
pub const DEFAULT_PREFETCH_CHUNK_BYTES: usize = 256 * 1024;
/// Generous body cap for `200 OK` full-file fallback transfers (`256 MiB`).
pub const MAX_PREFETCH_TRANSFER_BYTES: usize = 256 * 1024 * 1024;

/// Configuration for [`ChunkPrefetcher`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefetchConfig {
    /// Maximum total buffered audio bytes retained in RAM.
    pub max_ram_bytes: usize,
    /// Preferred byte-range fetch size.
    pub chunk_size: usize,
}

impl Default for PrefetchConfig {
    fn default() -> Self {
        Self {
            max_ram_bytes: DEFAULT_PREFETCH_RAM_BYTES,
            chunk_size: DEFAULT_PREFETCH_CHUNK_BYTES,
        }
    }
}

struct CachedChunk {
    start: u64,
    data: Bytes,
}

#[derive(Default)]
struct RingState {
    chunks: VecDeque<CachedChunk>,
    used_bytes: usize,
    etag: Option<String>,
    total_size: Option<u64>,
}

impl RingState {
    fn clear(&mut self) {
        self.chunks.clear();
        self.used_bytes = 0;
        self.etag = None;
        self.total_size = None;
    }

    fn insert(&mut self, start: u64, data: Bytes, max_ram_bytes: usize) {
        if data.is_empty() || max_ram_bytes == 0 {
            return;
        }
        let len = data.len();
        if len > max_ram_bytes {
            self.chunks.clear();
            self.used_bytes = 0;
            return;
        }
        while self.used_bytes.saturating_add(len) > max_ram_bytes {
            let Some(evicted) = self.chunks.pop_front() else {
                break;
            };
            self.used_bytes = self.used_bytes.saturating_sub(evicted.data.len());
        }
        self.used_bytes = self.used_bytes.saturating_add(len);
        self.chunks.push_back(CachedChunk { start, data });
    }

    fn lookup(&self, offset: u64) -> Option<Bytes> {
        for chunk in &self.chunks {
            let end = chunk
                .start
                .saturating_add(u64::try_from(chunk.data.len()).unwrap_or(u64::MAX));
            if offset >= chunk.start && offset < end {
                let rel = usize::try_from(offset - chunk.start).ok()?;
                return Some(chunk.data.slice(rel..));
            }
        }
        None
    }
}

/// Abortable generation-aware HTTP byte-range prefetcher backed by a bounded RAM ring.
pub struct ChunkPrefetcher {
    config: PrefetchConfig,
    generation: AtomicU64,
    gen_tx: watch::Sender<u64>,
    ring: Mutex<RingState>,
    logger: Arc<dyn Logger>,
}

impl ChunkPrefetcher {
    /// Construct a new prefetcher with the given RAM cap, initial generation id, and logger.
    pub fn new(config: PrefetchConfig, initial_generation: u64, logger: Arc<dyn Logger>) -> Self {
        let (gen_tx, _) = watch::channel(initial_generation);
        Self {
            config,
            generation: AtomicU64::new(initial_generation),
            gen_tx,
            ring: Mutex::new(RingState::default()),
            logger,
        }
    }

    /// Construct with default configuration (`16 MiB` RAM cap, generation `1`, `NoopLogger`).
    pub fn with_defaults() -> Self {
        Self::new(PrefetchConfig::default(), 1, Arc::new(NoopLogger))
    }

    /// Current generation id.
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Current bytes held in the bounded RAM ring.
    pub fn buffered_bytes(&self) -> usize {
        self.ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .used_bytes
    }

    /// Observed server `ETag`, if any.
    pub fn etag(&self) -> Option<String> {
        self.ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .etag
            .clone()
    }

    /// Observed total asset size in bytes, if any.
    pub fn total_size(&self) -> Option<u64> {
        self.ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .total_size
    }

    /// Increment `generation_id`, flush buffered chunks, and immediately abort in-flight fetches.
    pub fn bump_generation(&self) -> u64 {
        let next = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let _ = self.gen_tx.send(next);
        next
    }

    /// Fetch bytes starting at `offset` for `expected_generation`, serving from
    /// RAM when already cached or issuing an abortable HTTP `Range` + `If-Range`
    /// fetch via `client`.
    ///
    /// # Errors
    /// Returns `http.cancelled` immediately if `generation` advances before completion.
    pub async fn fetch_at(
        &self,
        client: &HttpClient,
        url: Url,
        auth_headers: &[(String, String)],
        expected_generation: u64,
        offset: u64,
    ) -> Fallible<RangeOutcome> {
        if self.current_generation() != expected_generation {
            return Err(self.cancelled_err(expected_generation));
        }

        let (cached, etag, total_size) = {
            let guard = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
            if self.current_generation() != expected_generation {
                return Err(self.cancelled_err(expected_generation));
            }
            (guard.lookup(offset), guard.etag.clone(), guard.total_size)
        };
        if let Some(data) = cached {
            if self.current_generation() != expected_generation {
                return Err(self.cancelled_err(expected_generation));
            }
            let len = u64::try_from(data.len()).unwrap_or(0);
            return Ok(RangeOutcome::Partial {
                data,
                start: offset,
                end_inclusive: offset.saturating_add(len.saturating_sub(1)),
                total_size: total_size.unwrap_or(offset.saturating_add(len)),
                etag,
            });
        }

        let chunk_span = u64::try_from(self.config.chunk_size.max(1)).unwrap_or(256 * 1024);
        let end = offset.saturating_add(chunk_span.saturating_sub(1));
        let mut headers = auth_headers.to_vec();
        headers.push(("Range".to_owned(), format!("bytes={offset}-{end}")));
        if let Some(tag) = etag.as_deref() {
            headers.push(("If-Range".to_owned(), tag.to_owned()));
        }

        let req = HttpRequest {
            method: Method::GET,
            url,
            headers,
            body: Bytes::new(),
            timeout: None,
            // Decouple 200 OK full-file fallback cap from max_ram_bytes so large
            // lossless tracks never fail when the server sends a full restart.
            max_body_bytes: Some(self.config.max_ram_bytes.max(MAX_PREFETCH_TRANSFER_BYTES)),
        };

        let mut gen_rx = self.gen_tx.subscribe();
        let response = tokio::select! {
            biased;
            () = wait_generation_change(&mut gen_rx, expected_generation) => {
                return Err(self.cancelled_err(expected_generation));
            }
            res = client.send_async(req) => res?,
        };

        if self.current_generation() != expected_generation {
            return Err(self.cancelled_err(expected_generation));
        }
        self.apply_response(response, expected_generation)
    }

    fn apply_response(
        &self,
        response: crate::client::HttpResponse,
        expected_generation: u64,
    ) -> Fallible<RangeOutcome> {
        let resp_etag = response.header("etag").map(str::to_owned);
        match response.status {
            206 => {
                let cr = response.header("content-range").ok_or_else(|| {
                    Box::new(ClientFailure::new(
                        failures::RANGE_INVALID,
                        RecoveryKind::Internal,
                        "206 response missing Content-Range header.",
                    ))
                })?;
                let (start, end_inc, total) = parse_content_range(cr)?;
                let expected_len = end_inc.checked_sub(start).and_then(|d| d.checked_add(1));
                if expected_len != u64::try_from(response.body.len()).ok() {
                    return Err(Box::new(ClientFailure::new(
                        failures::RANGE_INVALID,
                        RecoveryKind::Internal,
                        "206 response body length did not match Content-Range.",
                    )));
                }
                let mut guard = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
                if self.current_generation() != expected_generation {
                    return Err(self.cancelled_err(expected_generation));
                }
                if guard.etag.is_some() && guard.etag != resp_etag {
                    guard.clear();
                }
                guard.etag.clone_from(&resp_etag);
                guard.total_size = Some(total);
                guard.insert(start, response.body.clone(), self.config.max_ram_bytes);
                Ok(RangeOutcome::Partial {
                    data: response.body,
                    start,
                    end_inclusive: end_inc,
                    total_size: total,
                    etag: resp_etag,
                })
            }
            200 => {
                let total = u64::try_from(response.body.len()).unwrap_or(u64::MAX);
                let mut guard = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
                if self.current_generation() != expected_generation {
                    return Err(self.cancelled_err(expected_generation));
                }
                guard.clear();
                guard.etag.clone_from(&resp_etag);
                guard.total_size = Some(total);
                guard.insert(0, response.body.clone(), self.config.max_ram_bytes);
                Ok(RangeOutcome::FullRestart {
                    data: response.body,
                    total_size: total,
                    etag: resp_etag,
                })
            }
            416 => Ok(RangeOutcome::Unsatisfiable {
                total_size: response
                    .header("content-range")
                    .and_then(parse_unsatisfiable_total),
            }),
            status => Err(Box::new(
                ClientFailure::new(
                    failures::PROTOCOL_ERROR,
                    classify_status(status),
                    format!("Unexpected HTTP status {status} during audio range fetch."),
                )
                .with_http_status(status),
            )),
        }
    }

    fn cancelled_err(&self, expected: u64) -> Box<ClientFailure> {
        let current = self.current_generation();
        if self
            .logger
            .enabled(Level::Debug, log_events::PREFETCH_CANCELLED)
        {
            self.logger.emit(
                Level::Debug,
                log_events::PREFETCH_CANCELLED,
                &[
                    ("expected_gen", expected.log_value()),
                    ("current_gen", current.log_value()),
                ],
            );
        }
        Box::new(ClientFailure::new(
            failures::CANCELLED,
            RecoveryKind::Internal,
            "Prefetch cancelled by playback generation change.",
        ))
    }
}

fn classify_status(status: u16) -> RecoveryKind {
    match status {
        401 => RecoveryKind::AuthRevoked,
        404 => RecoveryKind::NotFound,
        408 | 429 | 500..=599 => RecoveryKind::ServerUnreachable,
        _ => RecoveryKind::Internal,
    }
}

async fn wait_generation_change(rx: &mut watch::Receiver<u64>, expected: u64) {
    loop {
        if *rx.borrow_and_update() != expected {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}
