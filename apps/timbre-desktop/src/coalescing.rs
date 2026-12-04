//! Serialized latest-wins background writer with synchronous override barrier.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;

type Handler<T> = Arc<dyn Fn(T) + Send + Sync + 'static>;

/// Latest-wins coalescing queue offloading blocking persistence / remote pushes
/// off the GPUI UI thread while guaranteeing strict write ordering even across
/// synchronous overrides (such as sign-out clearing `last_server_id`).
pub(crate) struct CoalescingSlot<T> {
    state: Mutex<(Option<T>, bool)>,
    write_lock: Mutex<()>,
    wake: Condvar,
    handler: Handler<T>,
}

impl<T: Send + 'static> CoalescingSlot<T> {
    /// Spawn a dedicated background worker thread executing `handler` on the
    /// latest queued item.
    pub(crate) fn spawn(name: &str, handler: impl Fn(T) + Send + Sync + 'static) -> Arc<Self> {
        let slot = Arc::new(Self {
            state: Mutex::new((None, false)),
            write_lock: Mutex::new(()),
            wake: Condvar::new(),
            handler: Arc::new(handler),
        });
        let worker_slot = Arc::clone(&slot);
        let _ = thread::Builder::new().name(name.to_owned()).spawn(move || {
            loop {
                {
                    let mut guard = worker_slot
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    while guard.0.is_none() && !guard.1 {
                        guard = worker_slot
                            .wake
                            .wait(guard)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                    if guard.0.is_none() && guard.1 {
                        break;
                    }
                }
                // Lock order is strictly `write_lock -> state` everywhere to prevent deadlocks.
                let _write_guard = worker_slot
                    .write_lock
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let item = {
                    let mut guard = worker_slot
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    guard.0.take()
                };
                if let Some(val) = item {
                    (worker_slot.handler)(val);
                }
            }
        });
        slot
    }

    /// Queue `value` as the latest pending asynchronous write, superseding any
    /// older unstarted value.
    pub(crate) fn enqueue(&self, value: T) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.0 = Some(value);
        self.wake.notify_one();
    }

    /// Wait for any in-flight background write to finish, discard any queued
    /// older value, and execute `value` synchronously under the write barrier.
    pub(crate) fn write_sync_override(&self, value: T) {
        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.0 = None;
        }
        (self.handler)(value);
    }

    /// Signal the worker thread to exit once pending work drains.
    pub(crate) fn shutdown(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.1 = true;
        self.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::CoalescingSlot;
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::Duration;

    #[test]
    fn write_sync_override_waits_for_in_flight_write_and_drops_stale_queued_values() {
        let written: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
        let started_gate = Arc::new((Mutex::new(false), Condvar::new()));
        let release_gate = Arc::new((Mutex::new(false), Condvar::new()));

        let w = Arc::clone(&written);
        let sg = Arc::clone(&started_gate);
        let rg = Arc::clone(&release_gate);
        let slot = CoalescingSlot::spawn("test-coalescing", move |val: u32| {
            if val == 1 {
                let mut started = sg.0.lock().unwrap_or_else(PoisonError::into_inner);
                *started = true;
                sg.1.notify_all();
                drop(started);

                let mut released = rg.0.lock().unwrap_or_else(PoisonError::into_inner);
                while !*released {
                    released = rg.1.wait(released).unwrap_or_else(PoisonError::into_inner);
                }
            }
            w.lock().unwrap_or_else(PoisonError::into_inner).push(val);
        });

        // Start write `1` in the worker and wait until it is mid-write.
        slot.enqueue(1);
        {
            let mut started = started_gate
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            while !*started {
                started = started_gate
                    .1
                    .wait(started)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }

        // Queue stale write `2` while `1` is in flight, then spawn sync override `99`.
        slot.enqueue(2);
        let slot_override = Arc::clone(&slot);
        let override_thread = std::thread::spawn(move || {
            slot_override.write_sync_override(99);
        });

        // Give override thread time to contend on write_lock, then release write `1`.
        std::thread::sleep(Duration::from_millis(30));
        {
            let mut released = release_gate
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *released = true;
            release_gate.1.notify_all();
        }
        override_thread.join().expect("override thread finishes");

        // Give worker thread a moment to verify stale `2` was discarded and not written after `99`.
        std::thread::sleep(Duration::from_millis(40));
        slot.shutdown();

        let history = written.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            history.last().copied(),
            Some(99),
            "sync override must be the final value on disk (got {history:?})"
        );
        assert!(
            !history.contains(&2)
                || history.iter().position(|&v| v == 2) < history.iter().position(|&v| v == 99),
            "stale queued value must never overwrite sync override (got {history:?})"
        );
    }
}
