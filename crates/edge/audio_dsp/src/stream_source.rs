//! Blocking chunk-backed streaming [`MediaSource`] channel for network audio.

use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use symphonia::core::io::MediaSource;

use crate::source::{AbortToken, source_aborted_io_error};

const STREAM_WAIT_POLL: Duration = Duration::from_millis(1);

struct StreamState {
    bytes: Vec<u8>,
    total_len: Option<u64>,
    seekable: bool,
    eof: bool,
    aborted: bool,
    error: Option<String>,
}

struct StreamShared {
    state: Mutex<StreamState>,
    ready: Condvar,
    writers: AtomicUsize,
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
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !guard.eof && !guard.aborted && guard.error.is_none() {
                guard.error = Some("stream writer dropped before completion".to_owned());
                self.shared.ready.notify_all();
            }
        }
    }
}

impl StreamWriter {
    /// Append received audio bytes and wake any waiting decoder read.
    pub fn push_chunk(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !guard.eof && !guard.aborted {
            guard.bytes.extend_from_slice(chunk);
            self.shared.ready.notify_all();
        }
    }

    /// Mark the stream complete (EOF) and wake any waiting reader.
    pub fn finish(&self) {
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.eof = true;
        if guard.total_len.is_none() {
            guard.total_len = u64::try_from(guard.bytes.len()).ok();
        }
        self.shared.ready.notify_all();
    }

    /// Signal an upstream I/O failure and wake any waiting reader.
    pub fn fail(&self, message: impl Into<String>) {
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.error = Some(message.into());
        self.shared.ready.notify_all();
    }

    /// Abort the stream immediately, unblocking any waiting read with `ConnectionAborted`.
    pub fn abort(&self) {
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.aborted = true;
        self.shared.ready.notify_all();
    }
}

/// Blocking chunk-backed streaming reader implementing [`MediaSource`].
pub struct StreamSource {
    shared: Arc<StreamShared>,
    pos: u64,
    abort: Option<AbortToken>,
}

impl StreamSource {
    /// Create a paired (`StreamWriter`, `StreamSource`) channel.
    pub fn channel(total_len: Option<u64>, seekable: bool) -> (StreamWriter, Self) {
        let shared = Arc::new(StreamShared {
            state: Mutex::new(StreamState {
                bytes: Vec::new(),
                total_len,
                seekable,
                eof: false,
                aborted: false,
                error: None,
            }),
            ready: Condvar::new(),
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
        if let Some(token) = &self.abort {
            token.check()?;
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
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.abort.as_ref().is_some_and(AbortToken::is_aborted) || guard.aborted {
                return Err(source_aborted_io_error());
            }
            if let Some(msg) = guard.error.as_deref() {
                return Err(io::Error::other(msg.to_owned()));
            }
            let cur_len = u64::try_from(guard.bytes.len()).unwrap_or(u64::MAX);
            if self.pos < cur_len {
                let start = usize::try_from(self.pos).map_err(|_| {
                    io::Error::new(ErrorKind::InvalidInput, "stream offset overflow")
                })?;
                let Some(avail) = guard.bytes.get(start..) else {
                    return Ok(0);
                };
                let count = avail.len().min(buf.len());
                if let (Some(src), Some(dst)) = (avail.get(..count), buf.get_mut(..count)) {
                    dst.copy_from_slice(src);
                    self.pos = self.pos.saturating_add(u64::try_from(count).unwrap_or(0));
                    return Ok(count);
                }
                return Ok(0);
            }
            if guard.eof {
                return Ok(0);
            }
            let (next_guard, _) = self
                .shared
                .ready
                .wait_timeout(guard, STREAM_WAIT_POLL)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next_guard;
        }
    }
}

impl Seek for StreamSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.check_abort()?;
        let guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !guard.seekable {
            return match pos {
                SeekFrom::Current(0) => Ok(self.pos),
                _ => Err(io::Error::new(
                    ErrorKind::Unsupported,
                    "stream is not seekable",
                )),
            };
        }
        let known_len = guard.total_len.or_else(|| {
            guard
                .eof
                .then(|| u64::try_from(guard.bytes.len()).unwrap_or(u64::MAX))
        });
        let next = match pos {
            SeekFrom::Start(offset) => offset,
            SeekFrom::Current(delta) => self
                .pos
                .checked_add_signed(delta)
                .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "negative stream seek"))?,
            SeekFrom::End(delta) => {
                let end = known_len.ok_or_else(|| {
                    io::Error::new(
                        ErrorKind::Unsupported,
                        "cannot seek from end of live stream",
                    )
                })?;
                end.checked_add_signed(delta).ok_or_else(|| {
                    io::Error::new(ErrorKind::InvalidInput, "negative end-relative seek")
                })?
            }
        };
        self.pos = next;
        Ok(self.pos)
    }
}

impl MediaSource for StreamSource {
    fn is_seekable(&self) -> bool {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .seekable
    }

    fn byte_len(&self) -> Option<u64> {
        let guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.total_len.or_else(|| {
            guard
                .eof
                .then(|| u64::try_from(guard.bytes.len()).ok())
                .flatten()
        })
    }
}
