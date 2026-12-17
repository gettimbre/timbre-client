//! Non-blocking handle coordinating the Linux MPRIS2 background worker thread.

use crate::linux_iface::MprisShared;
use crate::linux_worker::run_worker;
use crate::model::{MprisConfig, MprisState};
use crate::queue::MprisCommandQueue;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use timbre_client_kernel::{ArtId, Logger, PlaybackClock};

/// Resolver turning a cached [`ArtId`] into a local file path on disk.
pub type ArtPathResolver = Arc<dyn Fn(&ArtId) -> Option<PathBuf> + Send + Sync>;

#[derive(Default)]
struct Inbox {
    pending_state: Option<MprisState>,
    pending_seeked_ms: Option<u64>,
    shutdown: bool,
}

struct ReadyState {
    finished_init: bool,
    bus_name: Option<String>,
}

pub(crate) struct WorkerSync {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    ready: Condvar,
    ready_state: Mutex<ReadyState>,
}

impl WorkerSync {
    fn new(finished_init: bool, shutdown: bool) -> Self {
        Self {
            inbox: Mutex::new(Inbox {
                shutdown,
                ..Inbox::default()
            }),
            wake: Condvar::new(),
            ready: Condvar::new(),
            ready_state: Mutex::new(ReadyState {
                finished_init,
                bus_name: None,
            }),
        }
    }

    pub(crate) fn mark_ready(&self, bus_name: Option<String>) {
        let mut ready = self
            .ready_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        ready.finished_init = true;
        ready.bus_name = bus_name;
        self.ready.notify_all();
    }

    pub(crate) fn wait_for_work(&self) -> (Option<MprisState>, Option<u64>, bool) {
        let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        while !inbox.shutdown && inbox.pending_state.is_none() && inbox.pending_seeked_ms.is_none()
        {
            inbox = self
                .wake
                .wait(inbox)
                .unwrap_or_else(PoisonError::into_inner);
        }
        (
            inbox.pending_state.take(),
            inbox.pending_seeked_ms.take(),
            inbox.shutdown,
        )
    }
}

/// Live Linux MPRIS2 D-Bus service registered on the user session bus.
pub struct MprisService {
    shared: Arc<MprisShared>,
    sync: Arc<WorkerSync>,
    worker: Mutex<Option<JoinHandle<()>>>,
    shutdown_done: AtomicBool,
}

impl std::fmt::Debug for MprisService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MprisService")
            .field("bus_name", &self.bus_name())
            .finish_non_exhaustive()
    }
}

impl Drop for MprisService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl MprisService {
    /// Construct an inert service handle without touching the session D-Bus.
    pub fn disabled(clock: Arc<PlaybackClock>) -> Self {
        let commands = Arc::new(MprisCommandQueue::new());
        commands.close();
        Self {
            shared: Arc::new(MprisShared::new(clock, commands)),
            sync: Arc::new(WorkerSync::new(true, true)),
            worker: Mutex::new(None),
            shutdown_done: AtomicBool::new(true),
        }
    }

    /// Spawn the background MPRIS2 D-Bus worker thread.
    ///
    /// Never blocks the caller on session-bus I/O and degrades cleanly to a
    /// no-op if the session bus is unavailable.
    pub fn start(
        config: MprisConfig,
        clock: Arc<PlaybackClock>,
        art_resolver: ArtPathResolver,
        logger: Arc<dyn Logger>,
    ) -> Self {
        let commands = Arc::new(MprisCommandQueue::new());
        let shared = Arc::new(MprisShared::new(clock, commands));
        let sync = Arc::new(WorkerSync::new(false, false));

        let w_shared = Arc::clone(&shared);
        let w_sync = Arc::clone(&sync);
        let handle = std::thread::Builder::new()
            .name("timbre-mpris".to_owned())
            .spawn(move || {
                run_worker(&config, &w_shared, &w_sync, &art_resolver, logger.as_ref());
            })
            .ok();

        if handle.is_none() {
            sync.mark_ready(None);
        }

        Self {
            shared,
            sync,
            worker: Mutex::new(handle),
            shutdown_done: AtomicBool::new(false),
        }
    }

    /// Queue a state snapshot for artwork resolution, diffing, and
    /// `PropertiesChanged` emission on the background worker thread.
    pub fn publish_state(&self, state: MprisState) {
        if self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let mut inbox = self
            .sync
            .inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        inbox.pending_state = Some(state);
        self.sync.wake.notify_one();
    }

    /// Notify MPRIS2 listeners of a discontinuous seek to `position_ms`.
    pub fn notify_seeked(&self, position_ms: u64) {
        if self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        self.shared.record_seeked(position_ms);
        let mut inbox = self
            .sync
            .inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        inbox.pending_seeked_ms = Some(position_ms);
        self.sync.wake.notify_one();
    }

    /// Shared async command queue fed by inbound D-Bus method calls.
    pub fn command_queue(&self) -> Arc<MprisCommandQueue> {
        Arc::clone(&self.shared.commands)
    }

    /// Registered session-bus name once initialization completes, if available.
    pub fn bus_name(&self) -> Option<String> {
        self.sync
            .ready_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bus_name
            .clone()
    }

    /// Wait until session-bus registration finishes (or fails) and return the
    /// claimed well-known bus name, if any. Intended for integration tests.
    pub fn wait_until_ready(&self) -> Option<String> {
        let mut ready = self
            .sync
            .ready_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !ready.finished_init {
            ready = self
                .sync
                .ready
                .wait(ready)
                .unwrap_or_else(PoisonError::into_inner);
        }
        ready.bus_name.clone()
    }

    /// Idempotently stop the worker thread, close the command queue, and
    /// release the claimed D-Bus name.
    pub fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::AcqRel) {
            return;
        }
        self.shared.commands.close();
        {
            let mut inbox = self
                .sync
                .inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            inbox.shutdown = true;
            self.sync.wake.notify_all();
        }
        if let Some(handle) = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
    }
}
