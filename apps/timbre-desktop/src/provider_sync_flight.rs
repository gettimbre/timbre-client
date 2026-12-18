//! One running library pass per server and provider.
//!
//! Two passes for one provider sweep each other's rows, and a pass that
//! outlives an unlink would write the removed library back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use timbre_client_kernel::ServerId;

#[derive(Default)]
struct Pass {
    cancelled: bool,
    rerun: bool,
}

#[derive(Default)]
pub(crate) struct LibrarySyncs {
    passes: Mutex<HashMap<(ServerId, String), Pass>>,
    revision: AtomicU64,
}

impl LibrarySyncs {
    /// Grows whenever stored provider rows changed.
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn rows_changed(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// Claim the provider; `None` when a pass is already running.
    pub(crate) fn begin(self: &Arc<Self>, server: &ServerId, provider: &str) -> Option<SyncClaim> {
        let mut passes = self.lock();
        let key = (server.clone(), provider.to_owned());
        if passes.contains_key(&key) {
            return None;
        }
        passes.insert(key.clone(), Pass::default());
        Some(SyncClaim {
            syncs: Arc::clone(self),
            key,
            held: true,
        })
    }

    /// Claim the provider for a newly linked account. A running pass belongs
    /// to the previous one, so it is cancelled and its worker starts over.
    pub(crate) fn begin_for_new_account(
        self: &Arc<Self>,
        server: &ServerId,
        provider: &str,
    ) -> Option<SyncClaim> {
        let claim = self.begin(server, provider);
        if claim.is_none() {
            self.mark(server, provider, true);
        }
        claim
    }

    pub(crate) fn cancel(&self, server: &ServerId, provider: &str) {
        self.mark(server, provider, false);
    }

    pub(crate) fn is_cancelled(&self, server: &ServerId, provider: &str) -> bool {
        self.lock()
            .get(&(server.clone(), provider.to_owned()))
            .is_some_and(|p| p.cancelled)
    }

    fn mark(&self, server: &ServerId, provider: &str, rerun: bool) {
        if let Some(pass) = self.lock().get_mut(&(server.clone(), provider.to_owned())) {
            pass.cancelled = true;
            pass.rerun = rerun;
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<(ServerId, String), Pass>> {
        self.passes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ownership of one provider's pass. Dropping it frees the provider, so a
/// worker that panics or never starts does not block later passes.
pub(crate) struct SyncClaim {
    syncs: Arc<LibrarySyncs>,
    key: (ServerId, String),
    held: bool,
}

impl SyncClaim {
    pub(crate) fn provider(&self) -> &str {
        &self.key.1
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.syncs.is_cancelled(&self.key.0, &self.key.1)
    }

    /// End the pass. The claim comes back when the worker has to run again
    /// for the account that was linked meanwhile.
    pub(crate) fn finish(mut self) -> Option<Self> {
        {
            let mut passes = self.syncs.lock();
            if let Some(pass) = passes.get_mut(&self.key)
                && pass.rerun
            {
                *pass = Pass::default();
            } else {
                passes.remove(&self.key);
                self.held = false;
            }
        }
        self.held.then_some(self)
    }
}

impl Drop for SyncClaim {
    fn drop(&mut self) {
        if self.held {
            self.syncs.lock().remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_pass_waits_and_account_changes_discard_the_running_one() {
        let syncs = Arc::new(LibrarySyncs::default());
        let server = ServerId::new("srv_flight").unwrap();
        let tidal = syncs.begin(&server, "tidal").unwrap();
        assert!(syncs.begin(&server, "tidal").is_none());
        let yandex = syncs.begin(&server, "yandex").unwrap();

        syncs.cancel(&server, "tidal");
        assert!(tidal.is_cancelled());
        assert!(!yandex.is_cancelled());
        // Linked again while the old pass is still winding down.
        assert!(syncs.begin_for_new_account(&server, "tidal").is_none());
        let tidal = tidal.finish().expect("runs again for the new account");
        assert!(!tidal.is_cancelled());
        assert!(syncs.begin(&server, "tidal").is_none());
        assert!(tidal.finish().is_none());
        assert!(syncs.begin(&server, "tidal").is_some());
    }

    #[test]
    fn a_worker_that_dies_with_a_rerun_pending_frees_the_provider() {
        let syncs = Arc::new(LibrarySyncs::default());
        let server = ServerId::new("srv_flight").unwrap();
        let claim = syncs.begin(&server, "tidal").unwrap();
        assert!(syncs.begin_for_new_account(&server, "tidal").is_none());
        let worker = std::thread::spawn(move || {
            let _claim = claim;
            panic!("worker died");
        });
        assert!(worker.join().is_err());
        assert!(syncs.begin(&server, "tidal").is_some());
    }
}
