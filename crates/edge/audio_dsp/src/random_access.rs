//! Random-access seekable audio media adapter (`RandomAccessMedia` -> `RandomAccessSource`)
//! backed by bounded HTTP Range requests or custom storage readers without exposing
//! Symphonia types to higher workspace tiers.

use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;

use crate::source::AbortToken;

/// Platform- and backend-agnostic random-access byte reader for [`crate::AudioSource`].
///
/// Implementations (such as a bounded HTTP `Range` chunk cache) check `abort`
/// before and during blocking I/O so track switches, seeks, or fallback splices
/// cancel promptly without leaking background threads.
pub trait RandomAccessMedia: Send + Sync {
    /// Total byte length of the media asset, when known.
    fn byte_len(&self) -> Option<u64>;

    /// Whether arbitrary byte offsets can be read via `read_at`.
    fn is_seekable(&self) -> bool {
        true
    }

    /// Read bytes starting at absolute byte `offset` into `buf`.
    ///
    /// Returns `Ok(0)` only on EOF. Implementations should call `abort.check()?`
    /// before performing blocking network or disk I/O.
    ///
    /// # Errors
    /// Returns an `io::Error` on abort or underlying transport failure.
    fn read_at(&self, offset: u64, buf: &mut [u8], abort: &AbortToken) -> io::Result<usize>;
}

/// Stateful cursor wrapping a [`RandomAccessMedia`] implementation with an [`AbortToken`].
pub(crate) struct RandomAccessSource {
    reader: Arc<dyn RandomAccessMedia>,
    pos: u64,
    token: Option<AbortToken>,
}

impl RandomAccessSource {
    pub(crate) fn new(reader: Arc<dyn RandomAccessMedia>) -> Self {
        Self {
            reader,
            pos: 0,
            token: None,
        }
    }

    pub(crate) fn set_abort_token(&mut self, token: AbortToken) {
        self.token = Some(token);
    }

    pub(crate) fn is_seekable(&self) -> bool {
        self.reader.is_seekable()
    }

    pub(crate) fn byte_len(&self) -> Option<u64> {
        self.reader.byte_len()
    }
}

impl Read for RandomAccessSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(token) = &self.token else {
            return Err(io::Error::other("random-access source missing abort token"));
        };
        token.check()?;
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(len) = self.reader.byte_len()
            && self.pos >= len
        {
            return Ok(0);
        }
        let n = self.reader.read_at(self.pos, buf, token)?;
        if n == 0 && self.reader.byte_len().is_some_and(|len| self.pos < len) {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "truncated random-access media stream",
            ));
        }
        self.pos = self.pos.saturating_add(u64::try_from(n).unwrap_or(0));
        Ok(n)
    }
}

impl Seek for RandomAccessSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if let Some(token) = &self.token {
            token.check()?;
        }
        let target: i128 = match pos {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(delta) => i128::from(self.pos) + i128::from(delta),
            SeekFrom::End(delta) => {
                let len = self.reader.byte_len().ok_or_else(|| {
                    io::Error::new(
                        ErrorKind::Unsupported,
                        "cannot seek from end without length",
                    )
                })?;
                i128::from(len) + i128::from(delta)
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "seek before start of random-access media",
            ));
        }
        let clamped = u64::try_from(target).unwrap_or(u64::MAX);
        self.pos = clamped;
        Ok(self.pos)
    }
}
