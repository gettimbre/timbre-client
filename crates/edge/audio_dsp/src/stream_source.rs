//! Blocking chunk-backed streaming [`MediaSource`] channel for network audio.
//!
//! Non-seekable streams use a bounded chunk queue (`DEFAULT_STREAM_BUFFER_BYTES`)
//! that drops consumed chunks and applies backpressure to the producer so long
//! tracks and radio streams never grow memory unboundedly.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use symphonia::core::io::MediaSource;

use crate::source::{AbortToken, source_aborted_io_error};

/// Default bounded RAM ceiling for non-seekable streaming channels (`4 MiB`).
pub const DEFAULT_STREAM_BUFFER_BYTES: usize = 4 * 1024 * 1024;
const STREAM_WAIT_POLL: Duration = Duration::from_millis(5);

struct BoundedQueue {
    chunks: VecDeque<Vec<u8>>,
    front_offset: usize,
    buffered_bytes: usize,
    max_bytes: usize,
    total_written: u64,
}

impl BoundedQueue {
    fn new(max_bytes: usize) -> Self {
        Self {
            chunks: VecDeque::new(),
            front_offset: 0,
            buffered_bytes: 0,
            max_bytes: max_bytes.max(1024),
            total_written: 0,
        }
    }

    fn try_push(&mut self, chunk: &[u8]) -> bool {
        if self.buffered_bytes > 0 && self.buffered_bytes >= self.max_bytes {
            return false;
        }
        self.chunks.push_back(chunk.to_vec());
        self.buffered_bytes = self.buffered_bytes.saturating_add(chunk.len());
        let n = u64::try_from(chunk.len()).unwrap_or(0);
        self.total_written = self.total_written.saturating_add(n);
        true
    }

    fn read_into(&mut self, pos: &mut u64, buf: &mut [u8]) -> Option<usize> {
        let front = self.chunks.front()?;
        let count = front.len().saturating_sub(self.front_offset).min(buf.len());
        let src = front.get(self.front_offset..self.front_offset + count)?;
        let dst = buf.get_mut(..count)?;
        dst.copy_from_slice(src);
        self.front_offset += count;
        self.buffered_bytes = self.buffered_bytes.saturating_sub(count);
        *pos = pos.saturating_add(u64::try_from(count).unwrap_or(0));
        if self.front_offset >= front.len() {
            let _ = self.chunks.pop_front();
            self.front_offset = 0;
        }
        Some(count)
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.front_offset = 0;
        self.buffered_bytes = 0;
    }
}

enum BufferStorage {
    Bounded(BoundedQueue),
    Retained(Vec<u8>),
}

impl BufferStorage {
    fn read_into(&mut self, pos: &mut u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        match self {
            Self::Bounded(q) => Ok(q.read_into(pos, buf)),
            Self::Retained(bytes) => {
                let cur_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                if *pos >= cur_len {
                    return Ok(None);
                }
                let start = usize::try_from(*pos).map_err(|_| {
                    io::Error::new(ErrorKind::InvalidInput, "stream offset overflow")
                })?;
                let avail = bytes.get(start..).unwrap_or(&[]);
                let count = avail.len().min(buf.len());
                if let (Some(src), Some(dst)) = (avail.get(..count), buf.get_mut(..count)) {
                    dst.copy_from_slice(src);
                    *pos = pos.saturating_add(u64::try_from(count).unwrap_or(0));
                    return Ok(Some(count));
                }
                Ok(Some(0))
            }
        }
    }
}

struct StreamState {
    storage: BufferStorage,
    total_len: Option<u64>,
    eof: bool,
    aborted: bool,
    reader_dropped: bool,
    error: Option<String>,
}

impl StreamState {
    const fn is_seekable(&self) -> bool {
        matches!(self.storage, BufferStorage::Retained(_))
    }

    fn is_closed_for_writer(&self) -> bool {
        self.eof || self.aborted || self.reader_dropped || self.error.is_some()
    }

    fn written_len(&self) -> u64 {
        match &self.storage {
            BufferStorage::Bounded(q) => q.total_written,
            BufferStorage::Retained(bytes) => u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        }
    }

    fn known_len(&self) -> Option<u64> {
        self.total_len
            .or_else(|| self.eof.then(|| self.written_len()))
    }
}

struct StreamShared {
    state: Mutex<StreamState>,
    data_ready: Condvar,
    space_ready: Condvar,
    writers: AtomicUsize,
}

impl StreamShared {
    fn lock(&self) -> MutexGuard<'_, StreamState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake_all(&self) {
        self.data_ready.notify_all();
        self.space_ready.notify_all();
    }
}

/// Producer handle pushing sequentially fetched chunks into a [`StreamSource`].
pub struct StreamWriter {
    shared: Arc<StreamShared>,
}

impl Clone for StreamWriter {
    fn clone(&self) -> Self {
        let _ = self.shared.writers.fetch_add(1, Ordering::AcqRel);
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl Drop for StreamWriter {
    fn drop(&mut self) {
        if self.shared.writers.fetch_sub(1, Ordering::AcqRel) == 1 {
            let mut guard = self.shared.lock();
            if !guard.is_closed_for_writer() {
                guard.error = Some("stream writer dropped before completion".to_owned());
                self.shared.data_ready.notify_all();
            }
        }
    }
}

impl StreamWriter {
    /// Returns `true` when the consumer has dropped, aborted, finished, or failed.
    pub fn is_closed(&self) -> bool {
        self.shared.lock().is_closed_for_writer()
    }

    /// Append received audio bytes, blocking with backpressure when bounded.
    pub fn push_chunk(&self, chunk: &[u8]) {
        let _ = self.push_chunk_blocking(chunk, || false);
    }

    /// Append received audio bytes with backpressure, polling `is_cancelled` so
    /// network producers exit promptly if playback stops or seeks.
    pub fn push_chunk_blocking(&self, chunk: &[u8], is_cancelled: impl Fn() -> bool) -> bool {
        if chunk.is_empty() {
            return !self.is_closed() && !is_cancelled();
        }
        let mut guard = self.shared.lock();
        loop {
            if guard.is_closed_for_writer() || is_cancelled() {
                return false;
            }
            let accepted = match &mut guard.storage {
                BufferStorage::Retained(bytes) => {
                    bytes.extend_from_slice(chunk);
                    true
                }
                BufferStorage::Bounded(q) => q.try_push(chunk),
            };
            if accepted {
                self.shared.data_ready.notify_all();
                return true;
            }
            let (next_guard, _) = self
                .shared
                .space_ready
                .wait_timeout(guard, STREAM_WAIT_POLL)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next_guard;
        }
    }

    /// Mark the stream complete (EOF) and wake any waiting reader.
    pub fn finish(&self) {
        let mut guard = self.shared.lock();
        guard.eof = true;
        if guard.total_len.is_none() {
            guard.total_len = Some(guard.written_len());
        }
        self.shared.wake_all();
    }

    /// Signal an upstream I/O failure and wake any waiting reader.
    pub fn fail(&self, message: impl Into<String>) {
        self.shared.lock().error = Some(message.into());
        self.shared.wake_all();
    }

    /// Abort the stream immediately, unblocking waiting readers and producers.
    pub fn abort(&self) {
        self.shared.lock().aborted = true;
        self.shared.wake_all();
    }

    /// Current buffered unread bytes held in RAM (primarily for diagnostics/tests).
    pub fn buffered_bytes(&self) -> usize {
        match &self.shared.lock().storage {
            BufferStorage::Bounded(q) => q.buffered_bytes,
            BufferStorage::Retained(bytes) => bytes.len(),
        }
    }
}

/// Blocking chunk-backed streaming reader implementing [`MediaSource`].
pub struct StreamSource {
    shared: Arc<StreamShared>,
    pos: u64,
    abort: Option<AbortToken>,
}

impl Drop for StreamSource {
    fn drop(&mut self) {
        let mut guard = self.shared.lock();
        guard.reader_dropped = true;
        if let BufferStorage::Bounded(q) = &mut guard.storage {
            q.clear();
        }
        self.shared.space_ready.notify_all();
    }
}

impl StreamSource {
    /// Create a paired (`StreamWriter`, `StreamSource`) channel.
    pub fn channel(total_len: Option<u64>, seekable: bool) -> (StreamWriter, Self) {
        let storage = if seekable {
            BufferStorage::Retained(Vec::new())
        } else {
            BufferStorage::Bounded(BoundedQueue::new(DEFAULT_STREAM_BUFFER_BYTES))
        };
        Self::with_storage(total_len, storage)
    }

    /// Create a non-seekable paired channel bounded to `max_buffered_bytes`.
    pub fn bounded_channel(
        total_len: Option<u64>,
        max_buffered_bytes: usize,
    ) -> (StreamWriter, Self) {
        Self::with_storage(
            total_len,
            BufferStorage::Bounded(BoundedQueue::new(max_buffered_bytes)),
        )
    }

    fn with_storage(total_len: Option<u64>, storage: BufferStorage) -> (StreamWriter, Self) {
        let shared = Arc::new(StreamShared {
            state: Mutex::new(StreamState {
                storage,
                total_len,
                eof: false,
                aborted: false,
                reader_dropped: false,
                error: None,
            }),
            data_ready: Condvar::new(),
            space_ready: Condvar::new(),
            writers: AtomicUsize::new(1),
        });
        (
            StreamWriter {
                shared: Arc::clone(&shared),
            },
            Self {
                shared,
                pos: 0,
                abort: None,
            },
        )
    }

    /// Attach a generation abort token to this stream source.
    pub fn set_abort_token(&mut self, token: AbortToken) {
        self.abort = Some(token);
    }

    fn check_abort(&self) -> io::Result<()> {
        if self.abort.as_ref().is_some_and(AbortToken::is_aborted) {
            self.shared.lock().aborted = true;
            self.shared.space_ready.notify_all();
            return Err(source_aborted_io_error());
        }
        Ok(())
    }
}

impl Read for StreamSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check_abort()?;
        if buf.is_empty() {
            return Ok(0);
        }
        let mut guard = self.shared.lock();
        loop {
            if self.abort.as_ref().is_some_and(AbortToken::is_aborted) || guard.aborted {
                guard.aborted = true;
                self.shared.space_ready.notify_all();
                return Err(source_aborted_io_error());
            }
            if let Some(msg) = guard.error.as_deref() {
                return Err(io::Error::other(msg.to_owned()));
            }
            if let Some(count) = guard.storage.read_into(&mut self.pos, buf)? {
                self.shared.space_ready.notify_all();
                return Ok(count);
            }
            if guard.eof {
                return Ok(0);
            }
            let (next_guard, _) = self
                .shared
                .data_ready
                .wait_timeout(guard, STREAM_WAIT_POLL)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next_guard;
        }
    }
}

impl Seek for StreamSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.check_abort()?;
        let guard = self.shared.lock();
        if !guard.is_seekable() {
            return match pos {
                SeekFrom::Current(0) => Ok(self.pos),
                _ => Err(io::Error::new(ErrorKind::Unsupported, "not seekable")),
            };
        }
        let inv = || io::Error::new(ErrorKind::InvalidInput, "negative seek");
        self.pos = match pos {
            SeekFrom::Start(offset) => offset,
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta).ok_or_else(inv)?,
            SeekFrom::End(delta) => {
                let end = guard
                    .known_len()
                    .ok_or_else(|| io::Error::new(ErrorKind::Unsupported, "unknown length"))?;
                end.checked_add_signed(delta).ok_or_else(inv)?
            }
        };
        Ok(self.pos)
    }
}

impl MediaSource for StreamSource {
    fn is_seekable(&self) -> bool {
        self.shared.lock().is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.shared.lock().known_len()
    }
}
