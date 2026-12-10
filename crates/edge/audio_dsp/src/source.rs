//! Abortable generation-aware audio byte sources for local files, in-memory
//! buffers, and streaming network chunks.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::{self, Cursor, ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use symphonia::core::io::MediaSource;

pub use crate::random_access::RandomAccessMedia;
use crate::random_access::RandomAccessSource;
pub use crate::stream_source::{DEFAULT_STREAM_BUFFER_BYTES, StreamSource, StreamWriter};

/// Marker payload attached to `io::ErrorKind::ConnectionAborted` when a
/// generation change or per-source cancellation aborts a read/seek.
///
/// Using `ConnectionAborted` instead of `Interrupted` guarantees Symphonia's
/// `MediaSourceStream::read_buf_exact` exits immediately instead of retrying
/// forever in its `EINTR` loop.
#[derive(Debug)]
struct SourceAborted;

impl fmt::Display for SourceAborted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("audio source read aborted")
    }
}

impl Error for SourceAborted {}

pub(crate) fn source_aborted_io_error() -> io::Error {
    io::Error::new(ErrorKind::ConnectionAborted, SourceAborted)
}

pub(crate) fn is_source_aborted(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(<dyn Error + Send + Sync>::is::<SourceAborted>)
        || err.kind() == ErrorKind::ConnectionAborted
}

/// Generation-aware abort token checked on every blocking read or seek so a
/// seek, track switch, or fallback splice interrupts stale I/O immediately.
#[derive(Clone, Debug)]
pub struct AbortToken {
    generation: Arc<AtomicU64>,
    expected_generation: u64,
    cancel: Option<Arc<AtomicBool>>,
}

impl AbortToken {
    /// Construct a token valid only while `generation` equals `expected_generation`.
    pub fn new(generation: Arc<AtomicU64>, expected_generation: u64) -> Self {
        Self {
            generation,
            expected_generation,
            cancel: None,
        }
    }

    /// Construct a token checked against both a generation atomic and a per-source flag.
    pub fn with_cancel(
        generation: Arc<AtomicU64>,
        expected_generation: u64,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            generation,
            expected_generation,
            cancel: Some(cancel),
        }
    }

    /// Returns `true` when the active generation moved past this token or `cancel` fired.
    pub fn is_aborted(&self) -> bool {
        self.generation.load(Ordering::Acquire) != self.expected_generation
            || self
                .cancel
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    /// Return `ErrorKind::ConnectionAborted` carrying `SourceAborted` when aborted.
    ///
    /// # Errors
    /// Returns `io::ErrorKind::ConnectionAborted` when [`Self::is_aborted`] is `true`.
    pub fn check(&self) -> io::Result<()> {
        if self.is_aborted() {
            Err(source_aborted_io_error())
        } else {
            Ok(())
        }
    }
}

/// Owned in-memory byte buffer audio source.
pub struct MemorySource {
    cursor: Cursor<Vec<u8>>,
    len: u64,
}

impl MemorySource {
    /// Wrap encoded audio bytes as a seekable source.
    pub fn new(bytes: Vec<u8>) -> Self {
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        Self {
            cursor: Cursor::new(bytes),
            len,
        }
    }
}

/// Local filesystem audio source backed by an open [`File`].
pub struct FileSource {
    file: File,
    len: Option<u64>,
}

impl FileSource {
    /// Wrap an already-opened [`File`].
    pub fn new(file: File) -> Self {
        let len = file.metadata().ok().map(|meta| meta.len());
        Self { file, len }
    }
}

/// Source payload handed to [`crate::AudioEngine`] for track playback or preload.
pub struct AudioSource {
    kind: AudioSourceKind,
    container_hint: Option<String>,
}

enum AudioSourceKind {
    Memory(MemorySource),
    File(FileSource),
    Stream(StreamSource),
    RandomAccess(RandomAccessSource),
}

impl AudioSource {
    /// Construct an in-memory audio source with an optional container hint (`"flac"`, `"opus"`, ...).
    pub fn from_bytes(bytes: impl Into<Vec<u8>>, container_hint: Option<String>) -> Self {
        Self {
            kind: AudioSourceKind::Memory(MemorySource::new(bytes.into())),
            container_hint,
        }
    }

    /// Construct a file-backed audio source with an optional container hint.
    pub fn from_file(file: File, container_hint: Option<String>) -> Self {
        Self {
            kind: AudioSourceKind::File(FileSource::new(file)),
            container_hint,
        }
    }

    /// Construct a streaming chunk-backed audio source with an optional container hint.
    pub fn from_stream(stream: StreamSource, container_hint: Option<String>) -> Self {
        Self {
            kind: AudioSourceKind::Stream(stream),
            container_hint,
        }
    }

    /// Construct a random-access seekable audio source (for example backed by
    /// bounded HTTP `Range` requests) with an optional container hint.
    pub fn from_random_access(
        reader: Arc<dyn RandomAccessMedia>,
        container_hint: Option<String>,
    ) -> Self {
        Self {
            kind: AudioSourceKind::RandomAccess(RandomAccessSource::new(reader)),
            container_hint,
        }
    }

    pub(crate) fn container_hint(&self) -> Option<&str> {
        self.container_hint.as_deref()
    }

    pub(crate) fn into_abortable(self, token: AbortToken) -> AbortableSource {
        let kind = match self.kind {
            AudioSourceKind::Memory(m) => AudioSourceKind::Memory(m),
            AudioSourceKind::File(f) => AudioSourceKind::File(f),
            AudioSourceKind::Stream(mut s) => {
                s.set_abort_token(token.clone());
                AudioSourceKind::Stream(s)
            }
            AudioSourceKind::RandomAccess(mut r) => {
                r.set_abort_token(token.clone());
                AudioSourceKind::RandomAccess(r)
            }
        };
        AbortableSource {
            kind,
            token,
            peek_buf: [0u8; 64],
            peek_pos: 0,
            peek_len: 0,
        }
    }
}

/// Generation-aware [`MediaSource`] wrapper used by both Opus and Symphonia decoders.
pub(crate) struct AbortableSource {
    kind: AudioSourceKind,
    token: AbortToken,
    peek_buf: [u8; 64],
    peek_pos: usize,
    peek_len: usize,
}

impl AbortableSource {
    /// Peek up to 64 leading bytes without advancing the logical read cursor,
    /// allowing container sniffing on non-seekable streams without calling `seek`.
    pub(crate) fn peek_header(&mut self) -> io::Result<&[u8]> {
        if self.peek_len == 0 {
            let mut total = 0usize;
            while total < self.peek_buf.len() {
                self.token.check()?;
                let Some(dst) = self.peek_buf.get_mut(total..) else {
                    break;
                };
                let n = match &mut self.kind {
                    AudioSourceKind::Memory(m) => m.cursor.read(dst)?,
                    AudioSourceKind::File(f) => f.file.read(dst)?,
                    AudioSourceKind::Stream(s) => s.read(dst)?,
                    AudioSourceKind::RandomAccess(r) => r.read(dst)?,
                };
                if n == 0 {
                    break;
                }
                total += n;
            }
            self.peek_len = total;
            self.peek_pos = 0;
        }
        Ok(self
            .peek_buf
            .get(self.peek_pos..self.peek_len)
            .unwrap_or(&[]))
    }
}

impl Read for AbortableSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.token.check()?;
        if self.peek_pos < self.peek_len {
            let avail = self.peek_len - self.peek_pos;
            let count = avail.min(buf.len());
            if let (Some(src), Some(dst)) = (
                self.peek_buf.get(self.peek_pos..self.peek_pos + count),
                buf.get_mut(..count),
            ) {
                dst.copy_from_slice(src);
                self.peek_pos += count;
                return Ok(count);
            }
        }
        match &mut self.kind {
            AudioSourceKind::Memory(m) => m.cursor.read(buf),
            AudioSourceKind::File(f) => f.file.read(buf),
            AudioSourceKind::Stream(s) => s.read(buf),
            AudioSourceKind::RandomAccess(r) => r.read(buf),
        }
    }
}

impl Seek for AbortableSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.token.check()?;
        let unread = u64::try_from(self.peek_len.saturating_sub(self.peek_pos)).unwrap_or(0);
        if pos == SeekFrom::Current(0) {
            let raw = match &mut self.kind {
                AudioSourceKind::Memory(m) => m.cursor.stream_position()?,
                AudioSourceKind::File(f) => f.file.stream_position()?,
                AudioSourceKind::Stream(s) => s.stream_position()?,
                AudioSourceKind::RandomAccess(r) => r.stream_position()?,
            };
            return Ok(raw.saturating_sub(unread));
        }
        if !self.is_seekable() {
            return match &mut self.kind {
                AudioSourceKind::Stream(s) => s.seek(pos),
                AudioSourceKind::Memory(_)
                | AudioSourceKind::File(_)
                | AudioSourceKind::RandomAccess(_) => {
                    Err(io::Error::new(ErrorKind::Unsupported, "not seekable"))
                }
            };
        }
        let adjusted = match pos {
            SeekFrom::Current(delta) => {
                let unread_i64 = i64::try_from(unread).unwrap_or(0);
                SeekFrom::Current(delta.saturating_sub(unread_i64))
            }
            other => other,
        };
        self.peek_pos = 0;
        self.peek_len = 0;
        match &mut self.kind {
            AudioSourceKind::Memory(m) => m.cursor.seek(adjusted),
            AudioSourceKind::File(f) => f.file.seek(adjusted),
            AudioSourceKind::Stream(s) => s.seek(adjusted),
            AudioSourceKind::RandomAccess(r) => r.seek(adjusted),
        }
    }
}

impl MediaSource for AbortableSource {
    fn is_seekable(&self) -> bool {
        match &self.kind {
            AudioSourceKind::Memory(_) | AudioSourceKind::File(_) => true,
            AudioSourceKind::Stream(s) => s.is_seekable(),
            AudioSourceKind::RandomAccess(r) => r.is_seekable(),
        }
    }

    fn byte_len(&self) -> Option<u64> {
        match &self.kind {
            AudioSourceKind::Memory(m) => Some(m.len),
            AudioSourceKind::File(f) => f.len,
            AudioSourceKind::Stream(s) => s.byte_len(),
            AudioSourceKind::RandomAccess(r) => r.byte_len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions, ReadBytes};

    use super::*;

    #[test]
    fn symphonia_read_buf_exact_exits_immediately_on_source_abort() {
        let generation = Arc::new(AtomicU64::new(1));
        let cancel = Arc::new(AtomicBool::new(false));
        let token = AbortToken::with_cancel(Arc::clone(&generation), 1, Arc::clone(&cancel));
        let (_writer, stream) = StreamSource::channel(Some(1024), false);
        let source = AudioSource::from_stream(stream, None).into_abortable(token);
        let mut mss = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());

        let cancel_bg = Arc::clone(&cancel);
        let killer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(15));
            cancel_bg.store(true, Ordering::Release);
        });

        let started = Instant::now();
        let mut buf = [0u8; 64];
        let err = ReadBytes::read_buf_exact(&mut mss, &mut buf)
            .expect_err("cancelled read_buf_exact must abort instead of looping");
        killer.join().unwrap();

        assert!(is_source_aborted(&err), "unexpected error: {err:?}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "read_buf_exact took too long to abort: {:?}",
            started.elapsed()
        );
    }
}
