//! Bounded 256 KiB chunk LRU random-access media source over HTTP `Range`
//! requests, reading a few chunks ahead of the decoder.

use crate::events::log_events;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{Level, LogValue, Logger, TrackId};
use timbre_edge_audio_dsp::{AbortToken, RandomAccessMedia};
use timbre_edge_http::failures as http_failures;

const RANGE_CHUNK_BYTES: u64 = 256 * 1024;
const RANGE_CACHE_MAX_CHUNKS: usize = 16;
/// 1 MiB: about 6 s of CD-quality FLAC, against 2 s of PCM in the ring.
const READ_AHEAD_CHUNKS: u64 = 4;
const READ_AHEAD_POLL: Duration = Duration::from_millis(20);

struct RangeCacheState {
    order: VecDeque<u64>,
    chunks: HashMap<u64, Vec<u8>>,
    etag: Option<String>,
    in_flight: HashSet<u64>,
    reading_ahead: bool,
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
    filled: Condvar,
    logger: Arc<dyn Logger>,
    me: Weak<Self>,
}

impl HttpRangeMediaSource {
    pub(crate) fn new(
        backend: Arc<TimbreApiBackend>,
        track_id: TrackId,
        total_size: u64,
        logger: Arc<dyn Logger>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            backend,
            track_id,
            total_size,
            cache: Mutex::new(RangeCacheState {
                order: VecDeque::with_capacity(RANGE_CACHE_MAX_CHUNKS),
                chunks: HashMap::with_capacity(RANGE_CACHE_MAX_CHUNKS),
                etag: None,
                in_flight: HashSet::new(),
                reading_ahead: false,
            }),
            filled: Condvar::new(),
            logger,
            me: me.clone(),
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

impl HttpRangeMediaSource {
    /// Wait while a read-ahead fetch holds `chunk_idx`; `true` if it did.
    fn wait_for_read_ahead(&self, chunk_idx: u64, abort: &AbortToken) -> io::Result<bool> {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let mut waited = false;
        while guard.in_flight.contains(&chunk_idx) {
            waited = true;
            abort.check()?;
            guard = self
                .filled
                .wait_timeout(guard, READ_AHEAD_POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        Ok(waited)
    }

    /// Fetch the chunks after `chunk_idx` on one background thread, so the
    /// decoder finds them cached instead of waiting on the network with only
    /// the PCM ring to play from.
    fn read_ahead(&self, chunk_idx: u64, abort: &AbortToken) {
        let Some(this) = self.me.upgrade() else {
            return;
        };
        let wanted: Vec<u64> = {
            let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.reading_ahead {
                return;
            }
            let wanted: Vec<u64> = (1..=READ_AHEAD_CHUNKS)
                .map(|step| chunk_idx.saturating_add(step))
                .take_while(|idx| idx.saturating_mul(RANGE_CHUNK_BYTES) < self.total_size)
                .filter(|idx| !guard.chunks.contains_key(idx) && !guard.in_flight.contains(idx))
                .collect();
            if wanted.is_empty() {
                return;
            }
            guard.reading_ahead = true;
            guard.in_flight.extend(wanted.iter().copied());
            wanted
        };
        let abort = abort.clone();
        let spawned = std::thread::Builder::new()
            .name("timbre-range-read-ahead".to_owned())
            .spawn({
                let this = Arc::clone(&this);
                let wanted = wanted.clone();
                move || {
                    for idx in &wanted {
                        if abort.is_aborted() {
                            break;
                        }
                        let _ = this.fetch_chunk(*idx, &abort);
                        this.settle(&[*idx], false);
                    }
                    this.settle(&wanted, true);
                }
            });
        if spawned.is_err() {
            this.settle(&wanted, true);
        }
    }

    fn settle(&self, chunks: &[u64], done: bool) {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        for idx in chunks {
            guard.in_flight.remove(idx);
        }
        if done {
            guard.reading_ahead = false;
        }
        drop(guard);
        self.filled.notify_all();
    }

    fn fetch_chunk(&self, chunk_idx: u64, abort: &AbortToken) -> io::Result<()> {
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
                let status = err.http_status.unwrap_or(0);
                self.logger.emit(
                    Level::Warn,
                    log_events::STREAM_READ_FAILED,
                    &[
                        ("track_id", self.track_id.as_str().log_value()),
                        ("offset", chunk_start.log_value()),
                        ("http_status", status.log_value()),
                        ("code", err.code.as_str().log_value()),
                        (
                            "server_code",
                            err.server_code.as_deref().unwrap_or("").log_value(),
                        ),
                        ("message", err.public_message.as_str().log_value()),
                        ("detail", err.detail.as_deref().unwrap_or("").log_value()),
                    ],
                );
                crate::stream_fault::record(&self.track_id, &err);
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
            // A short chunk would read as EOF at its end for as long as it
            // stays cached. Decoders take `UnexpectedEof` for the end too.
            let want =
                usize::try_from(chunk_end.saturating_add(1) - chunk_start).unwrap_or(usize::MAX);
            let mut data = fetched.data;
            if data.len() < want {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "range body ended early",
                ));
            }
            data.truncate(want);
            self.insert_chunk(chunk_idx, data, fetched.etag);
        }
        Ok(())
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
        loop {
            if let Some(n) = self.copy_from_cached(chunk_idx, offset_in_chunk, buf) {
                self.read_ahead(chunk_idx, abort);
                return Ok(n);
            }
            if !self.wait_for_read_ahead(chunk_idx, abort)? {
                break;
            }
        }
        self.fetch_chunk(chunk_idx, abort)?;
        self.read_ahead(chunk_idx, abort);
        Ok(self
            .copy_from_cached(chunk_idx, offset_in_chunk, buf)
            .unwrap_or(0))
    }
}

#[cfg(test)]
#[path = "range_source_tests.rs"]
mod tests;
