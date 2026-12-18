//! One running library pass per server and provider.
//!
//! Two passes for one provider sweep each other's rows, and a pass that
//! outlives an unlink would write the removed library back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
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

    /// Claim the provider; `false` when a pass is already running.
    pub(crate) fn begin(&self, server: &ServerId, provider: &str) -> bool {
        let mut passes = self.lock();
        let key = (server.clone(), provider.to_owned());
        if passes.contains_key(&key) {
            return false;
        }
        passes.insert(key, Pass::default());
        true
    }

    /// Claim the provider for a newly linked account. A running pass belongs
    /// to the previous one, so it is cancelled and its worker starts over.
    pub(crate) fn begin_for_new_account(&self, server: &ServerId, provider: &str) -> bool {
        if self.begin(server, provider) {
            return true;
        }
        self.mark(server, provider, true);
        false
    }

    pub(crate) fn cancel(&self, server: &ServerId, provider: &str) {
        self.mark(server, provider, false);
    }

    pub(crate) fn is_cancelled(&self, server: &ServerId, provider: &str) -> bool {
        self.lock()
            .get(&(server.clone(), provider.to_owned()))
            .is_some_and(|p| p.cancelled)
    }

    /// End the pass. `true` keeps the claim: the worker has to run again for
    /// the account that was linked meanwhile.
    pub(crate) fn finish(&self, server: &ServerId, provider: &str) -> bool {
        let mut passes = self.lock();
        let key = (server.clone(), provider.to_owned());
        let rerun = passes.remove(&key).is_some_and(|p| p.rerun);
        if rerun {
            passes.insert(key, Pass::default());
        }
        rerun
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_pass_waits_and_account_changes_discard_the_running_one() {
        let syncs = LibrarySyncs::default();
        let server = ServerId::new("srv_flight").unwrap();
        assert!(syncs.begin(&server, "tidal"));
        assert!(!syncs.begin(&server, "tidal"));
        assert!(syncs.begin(&server, "yandex"));

        syncs.cancel(&server, "tidal");
        assert!(syncs.is_cancelled(&server, "tidal"));
        assert!(!syncs.is_cancelled(&server, "yandex"));
        // Linked again while the old pass is still winding down.
        assert!(!syncs.begin_for_new_account(&server, "tidal"));
        assert!(syncs.finish(&server, "tidal"));
        assert!(!syncs.is_cancelled(&server, "tidal"));
        assert!(!syncs.begin(&server, "tidal"));
        assert!(!syncs.finish(&server, "tidal"));
        assert!(syncs.begin(&server, "tidal"));
    }
}
