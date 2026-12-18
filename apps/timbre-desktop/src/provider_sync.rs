//! Background per-provider library synchronization into SQLite.

use crate::account_epochs::AccountEpochs;
use crate::events::log_events;
use crate::host::{DesktopHost, now_ms};
use crate::provider_sync_flight::{LibrarySyncs, SyncClaim};
use crate::provider_sync_pass::sync_one_provider;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    Backend, Fallible, Level, LogValue, Logger, ProviderCatalog, ProviderHealth, ProviderStatus,
    ServerId,
};
use timbre_edge_storage::SqliteStorage;

/// Periodic background sync interval (30 minutes).
pub(crate) const PROVIDER_LIBRARY_SYNC_INTERVAL_MS: u64 = 30 * 60 * 1000;

/// Whether `status` should have its personal library synchronized.
///
/// Anonymous providers (`account_linked == false`) have no personal library.
pub(crate) fn is_library_sync_candidate(status: &ProviderStatus) -> bool {
    status.account_linked
        && status.health == ProviderHealth::Ready
        && !status.is_circuit_degraded()
        && status.has_capability(capability::TYPED_COLLECTIONS)
}

/// Everything a library pass needs besides the provider id.
#[derive(Clone)]
pub(crate) struct SyncWorker {
    storage: Arc<SqliteStorage>,
    server_id: ServerId,
    backend: Arc<TimbreApiBackend>,
    syncs: Arc<LibrarySyncs>,
    accounts: Arc<AccountEpochs>,
    logger: Arc<dyn Logger>,
}

impl SyncWorker {
    /// Start a pass for every eligible provider that has none running, and
    /// drop the rows of accounts that were unlinked on another device.
    fn sync_all(&self, providers: Vec<ProviderStatus>) {
        for status in providers {
            if !status.account_linked {
                self.discard(&status.id);
            } else if is_library_sync_candidate(&status)
                && let Some(claim) = self.syncs.begin(&self.server_id, &status.id)
            {
                self.spawn(claim);
            }
        }
    }

    /// A running pass is left alone: it may belong to an account linked after
    /// the status list was fetched.
    fn discard(&self, provider: &str) {
        let Some(claim) = self.syncs.begin(&self.server_id, provider) else {
            return;
        };
        self.accounts.account_changed(&self.server_id, provider);
        if let Ok(true) = self.storage.delete_provider_data(&self.server_id, provider) {
            self.syncs.rows_changed();
        }
        if let Some(claim) = claim.finish() {
            self.spawn(claim);
        }
    }

    fn spawn(&self, claim: SyncClaim) {
        let worker = self.clone();
        // A failed spawn drops the closure and the claim in it.
        let _ = std::thread::Builder::new()
            .name(format!("timbre-plib-{}", claim.provider()))
            .spawn(move || worker.run(claim));
    }

    fn run(&self, mut claim: SyncClaim) {
        loop {
            let provider = claim.provider();
            let result = sync_one_provider(
                &self.storage,
                &self.server_id,
                self.backend.as_ref(),
                provider,
                &self.syncs,
            );
            if claim.is_cancelled() {
                let _ = self.storage.delete_provider_data(&self.server_id, provider);
                self.syncs.rows_changed();
            } else {
                self.log(provider, &result);
            }
            // The claim is released last, so a new pass never loses its rows
            // to the cleanup above.
            let Some(next) = claim.finish() else {
                return;
            };
            claim = next;
        }
    }

    fn log(&self, provider: &str, result: &Fallible<usize>) {
        let pid = ("provider", provider.log_value());
        match result {
            Ok(items) => {
                let items = u64::try_from(*items).unwrap_or(u64::MAX);
                self.logger.emit(
                    Level::Info,
                    log_events::PROVIDER_SYNC,
                    &[pid, ("items", items.log_value())],
                );
            }
            Err(err) => self.logger.emit(
                Level::Warn,
                log_events::PROVIDER_SYNC,
                &[pid, ("code", err.code.as_str().log_value())],
            ),
        }
    }
}

impl DesktopHost {
    /// Fetch provider statuses and launch one library sync thread per eligible provider.
    pub(crate) fn spawn_provider_library_sync_all(&self) {
        if self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let (server_id, backend, has_providers) = {
            let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
            let Some(active) = guard.as_ref() else {
                return;
            };
            let Some(backend) = active.backend.clone() else {
                return;
            };
            (
                active.server.server_id.clone(),
                backend,
                active.has_providers,
            )
        };
        if !has_providers {
            return;
        }
        self.last_provider_sync_ms
            .store(now_ms(), Ordering::Release);
        let worker = self.sync_worker(server_id, Arc::clone(&backend));
        let _ = std::thread::Builder::new()
            .name("timbre-plib-list".to_owned())
            .spawn(move || {
                if let Ok(providers) = backend.providers() {
                    worker.sync_all(providers);
                }
            });
    }

    /// Launch a library sync pass for a single provider after linking its account.
    pub(crate) fn spawn_single_provider_library_sync(&self, status: &ProviderStatus) {
        if !is_library_sync_candidate(status) || self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let Ok((server_id, backend)) = self.require_online_backend() else {
            return;
        };
        if let Some(claim) = self
            .library_syncs
            .begin_for_new_account(&server_id, &status.id)
        {
            self.sync_worker(server_id, backend).spawn(claim);
        }
    }

    /// Drop everything cached for an unlinked account.
    pub(crate) fn forget_provider_account(&self, server_id: &ServerId, provider: &str) {
        self.library_syncs.cancel(server_id, provider);
        self.account_epochs.account_changed(server_id, provider);
        let _ = self.storage.delete_provider_data(server_id, provider);
        self.library_syncs.rows_changed();
    }

    fn sync_worker(&self, server_id: ServerId, backend: Arc<TimbreApiBackend>) -> SyncWorker {
        SyncWorker {
            storage: Arc::clone(&self.storage),
            server_id,
            backend,
            syncs: Arc::clone(&self.library_syncs),
            accounts: Arc::clone(&self.account_epochs),
            logger: Arc::clone(&self.logger),
        }
    }

    /// Trigger a full provider library sync pass when 30 minutes have elapsed.
    pub(crate) fn sync_provider_libraries_if_due_impl(&self) {
        let last = self.last_provider_sync_ms.load(Ordering::Acquire);
        let now = now_ms();
        let due = last == 0 || now.saturating_sub(last) >= PROVIDER_LIBRARY_SYNC_INTERVAL_MS;
        if due {
            self.spawn_provider_library_sync_all();
        }
    }

    pub(crate) fn stored_mixes_impl(&self) -> Fallible<timbre_ui_gpui::host::CachedMixFeed> {
        let server_id = self.active_server_id()?;
        let stored = self.storage.load_mix_sections(&server_id)?;
        Ok(timbre_ui_gpui::host::CachedMixFeed {
            sections: stored.sections,
            oldest_fetched_at_ms: stored.oldest_fetched_at_ms,
        })
    }

    pub(crate) fn refresh_mixes_impl(&self) -> Fallible<Vec<timbre_client_kernel::MixSection>> {
        let (server_id, backend) = self.require_online_backend()?;
        let requested = self.account_epochs.snapshot();
        let sections = backend.mix_feed()?;
        self.account_epochs
            .store_unchanged(&server_id, &requested, &sections, |sections| {
                let _ = self
                    .storage
                    .store_mix_sections(&server_id, sections, now_ms());
            });
        Ok(sections)
    }
}
