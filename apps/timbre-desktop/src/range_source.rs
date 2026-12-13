//! Bounded 256 KiB chunk LRU random-access media source over HTTP `Range` requests.

use crate::events::log_events;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{Level, LogValue, Logger, TrackId};
use timbre_edge_audio_dsp::{AbortToken, RandomAccessMedia};
use timbre_edge_http::failures as http_failures;

const RANGE_CHUNK_BYTES: u64 = 256 * 1024;
const RANGE_CACHE_MAX_CHUNKS: usize = 16;

struct RangeCacheState {
    order: VecDeque<u64>,
    chunks: HashMap<u64, Vec<u8>>,
    etag: Option<String>,
}

/// Bounded 256 KiB chunk LRU random-access media source over `/api/v1/stream/{id}`
/// HTTP `Range` requests.
///
/// Serves forward/tail seeks (`find_last_granule`, scrubber jumps, live DAC rate
/// re-seeks) in a single Range request without background feeder threads and
/// checks `AbortToken` cleanly on track switches.
pub(crate) struct HttpRangeMediaSource {
    backend: Arc<TimbreApiBackend>,
    track_id: TrackId,
    total_size: u64,
    cache: Mutex<RangeCacheState>,
    logger: Arc<dyn Logger>,
}

impl HttpRangeMediaSource {
    pub(crate) fn new(
        backend: Arc<TimbreApiBackend>,
        track_id: TrackId,
        total_size: u64,
        logger: Arc<dyn Logger>,
    ) -> Arc<Self> {
        Arc::new(Self {
            backend,
            track_id,
            total_size,
            cache: Mutex::new(RangeCacheState {
                order: VecDeque::with_capacity(RANGE_CACHE_MAX_CHUNKS),
                chunks: HashMap::with_capacity(RANGE_CACHE_MAX_CHUNKS),
                etag: None,
            }),
            logger,
        })
    }

    fn copy_from_cached(
        &self,
        chunk_idx: u64,
        offset_in_chunk: usize,
        dst: &mut [u8],
    ) -> Option<usize> {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let data = guard.chunks.get(&chunk_idx)?;
        let avail = data.len().saturating_sub(offset_in_chunk);
        let count = avail.min(dst.len());
        if let (Some(src), Some(out)) = (
            data.get(offset_in_chunk..offset_in_chunk + count),
            dst.get_mut(..count),
        ) {
            out.copy_from_slice(src);
        }
        if let Some(pos) = guard.order.iter().position(|&k| k == chunk_idx) {
            let _ = guard.order.remove(pos);
        }
        guard.order.push_back(chunk_idx);
        Some(count)
    }

    fn insert_chunk(&self, chunk_idx: u64, data: Vec<u8>, etag: Option<String>) {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(next_etag) = etag {
            if guard
                .etag
                .as_deref()
                .is_some_and(|prev| prev != next_etag.as_str())
            {
                guard.chunks.clear();
                guard.order.clear();
            }
            guard.etag = Some(next_etag);
        }
        if guard.chunks.insert(chunk_idx, data).is_none() {
            guard.order.push_back(chunk_idx);
        }
        while guard.chunks.len() > RANGE_CACHE_MAX_CHUNKS {
            if let Some(oldest) = guard.order.pop_front() {
                guard.chunks.remove(&oldest);
            }
        }
    }
}

impl RandomAccessMedia for HttpRangeMediaSource {
    fn byte_len(&self) -> Option<u64> {
        Some(self.total_size)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8], abort: &AbortToken) -> io::Result<usize> {
        abort.check()?;
        if buf.is_empty() || offset >= self.total_size {
            return Ok(0);
        }
        let chunk_idx = offset / RANGE_CHUNK_BYTES;
        let offset_in_chunk = usize::try_from(offset % RANGE_CHUNK_BYTES).unwrap_or(0);
        if let Some(n) = self.copy_from_cached(chunk_idx, offset_in_chunk, buf) {
            return Ok(n);
        }

        let etag = {
            let guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            guard.etag.clone()
        };
        let chunk_start = chunk_idx.saturating_mul(RANGE_CHUNK_BYTES);
        let chunk_end = chunk_start
            .saturating_add(RANGE_CHUNK_BYTES)
            .saturating_sub(1)
            .min(self.total_size.saturating_sub(1));

        let cancel_token = abort.clone();
        let fetched = self
            .backend
            .stream_range_cancelable(
                &self.track_id,
                chunk_start,
                chunk_end,
                etag.as_deref(),
                Arc::new(move || cancel_token.is_aborted()),
            )
            .map_err(|err| {
                if err.code == http_failures::CANCELLED || abort.is_aborted() {
                    return io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "range read cancelled",
                    );
                }
                self.logger.emit(
                    Level::Debug,
                    log_events::STREAM_FINISHED,
                    &[
                        ("track_id", self.track_id.as_str().log_value()),
                        ("bytes", offset.log_value()),
                        ("outcome", "error".log_value()),
                    ],
                );
                io::Error::other(err.public_message)
            })?;
        abort.check()?;

        // Handle 200 OK full payload gracefully when chunk_start > 0; reject mismatched 206 starts.
        if fetched.content_range_start == 0 && chunk_start > 0 {
            // A full body that stops before this chunk is a different (replaced)
            // file; caching the empty slice would read as EOF mid-track.
            if u64::try_from(fetched.data.len()).map_or(true, |len| len <= chunk_end) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "HTTP 200 body does not cover the requested range",
                ));
            }
            let start_u = usize::try_from(chunk_start).unwrap_or(fetched.data.len());
            let end_u = usize::try_from(chunk_end.saturating_add(1))
                .unwrap_or(fetched.data.len())
                .min(fetched.data.len());
            let slice = fetched.data.get(start_u..end_u).unwrap_or(&[]).to_vec();
            self.insert_chunk(chunk_idx, slice, fetched.etag);
        } else if fetched.content_range_start != chunk_start {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "mismatched HTTP 206 range start",
            ));
        } else {
            self.insert_chunk(chunk_idx, fetched.data, fetched.etag);
        }
        Ok(self
            .copy_from_cached(chunk_idx, offset_in_chunk, buf)
            .unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::HttpRangeMediaSource;
    use std::io::ErrorKind;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
    use timbre_client_kernel::{AuthCredential, NoopLogger, TrackId};
    use timbre_edge_audio_dsp::{AbortToken, RandomAccessMedia};
    use timbre_edge_http::{HttpClient, HttpClientConfig};

    #[test]
    fn stalled_range_read_aborts_promptly_on_cancel_token() {
        // Bind a local TCP listener that accepts and holds the socket open without replying.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("local addr");
        let stop_server = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop_server);
        let server_thread = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            let mut held = Vec::new();
            while !stop_flag.load(Ordering::Acquire) {
                if let Ok((stream, _)) = listener.accept() {
                    held.push(stream);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });

        let http = Arc::new(HttpClient::new(HttpClientConfig::default()).expect("http client"));
        let backend = Arc::new(
            TimbreApiBackend::new(
                http,
                TimbreApiConfig::new(format!("http://{addr}"), AuthCredential::None),
            )
            .expect("backend"),
        );
        let src = HttpRangeMediaSource::new(
            backend,
            TrackId::new("tr-stalled").expect("track id"),
            1_048_576,
            Arc::new(NoopLogger),
        );

        let generation = Arc::new(AtomicU64::new(1));
        let cancel = Arc::new(AtomicBool::new(false));
        let token = AbortToken::with_cancel(Arc::clone(&generation), 1, Arc::clone(&cancel));
        let cancel_bg = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            cancel_bg.store(true, Ordering::Release);
        });

        let started = Instant::now();
        let mut buf = [0_u8; 64];
        let err = src
            .read_at(0, &mut buf, &token)
            .expect_err("stalled read must abort");
        let elapsed = started.elapsed();

        stop_server.store(true, Ordering::Release);
        let _ = server_thread.join();

        assert_eq!(err.kind(), ErrorKind::ConnectionAborted);
        assert!(
            elapsed < Duration::from_secs(1),
            "cancel must abort stalled range read in < 1s (took {elapsed:?})"
        );
    }

    #[test]
    fn short_full_body_answer_fails_instead_of_ending_the_track() {
        use std::io::{Read, Write};
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("local addr");
        let server_thread = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0_u8; 4096];
                let _ = stream.read(&mut req);
                let body = vec![7_u8; 1000];
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        let http = Arc::new(HttpClient::new(HttpClientConfig::default()).expect("http client"));
        let backend = Arc::new(
            TimbreApiBackend::new(
                http,
                TimbreApiConfig::new(format!("http://{addr}"), AuthCredential::None),
            )
            .expect("backend"),
        );
        let src = HttpRangeMediaSource::new(
            backend,
            TrackId::new("tr-replaced").expect("track id"),
            1_048_576,
            Arc::new(NoopLogger),
        );
        let token = AbortToken::new(Arc::new(AtomicU64::new(1)), 1);
        let mut buf = [0_u8; 64];
        let res = src.read_at(300 * 1024, &mut buf, &token);
        let _ = server_thread.join();

        let err = res.expect_err("a body that does not cover the range must not read as EOF");
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }
}
