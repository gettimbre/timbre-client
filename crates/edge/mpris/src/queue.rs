//! Bounded pure-`std` async command queue bridging D-Bus calls into the UI loop.

use crate::model::MprisCommand;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

const MAX_QUEUED_COMMANDS: usize = 64;

#[derive(Default)]
struct Inner {
    commands: VecDeque<MprisCommand>,
    waker: Option<Waker>,
    closed: bool,
}

/// Thread-safe bounded queue delivering [`MprisCommand`]s with immediate async
/// wakeup and zero polling overhead.
#[derive(Default)]
pub struct MprisCommandQueue {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for MprisCommandQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("MprisCommandQueue")
            .field("len", &guard.commands.len())
            .field("closed", &guard.closed)
            .finish()
    }
}

impl MprisCommandQueue {
    /// Create an empty open command queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueue a command and wake any awaiting consumer immediately.
    ///
    /// Drops the oldest queued command when full so a burst of IPC calls cannot
    /// grow memory unboundedly.
    pub fn push(&self, command: MprisCommand) {
        let waker = {
            let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.closed {
                return;
            }
            if guard.commands.len() >= MAX_QUEUED_COMMANDS {
                let _ = guard.commands.pop_front();
            }
            guard.commands.push_back(command);
            guard.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Drain all currently queued commands without blocking.
    pub fn drain(&self) -> Vec<MprisCommand> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.commands.drain(..).collect()
    }

    /// Await the next [`MprisCommand`], resolving to `None` once closed and empty.
    pub fn next(&self) -> NextCommand<'_> {
        NextCommand { queue: self }
    }

    /// Mark the queue closed and wake any waiting consumer so it exits cleanly.
    pub fn close(&self) {
        let waker = {
            let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            guard.closed = true;
            guard.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Future returned by [`MprisCommandQueue::next`].
pub struct NextCommand<'a> {
    queue: &'a MprisCommandQueue,
}

impl Future for NextCommand<'_> {
    type Output = Option<MprisCommand>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self
            .queue
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(cmd) = guard.commands.pop_front() {
            return Poll::Ready(Some(cmd));
        }
        if guard.closed {
            return Poll::Ready(None);
        }
        guard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
