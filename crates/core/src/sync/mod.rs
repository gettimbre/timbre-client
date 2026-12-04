//! Pure headless multi-domain bootstrap and incremental delta sync coordinator.

mod runner;

use runner::{DomainState, SyncRun};
use timbre_client_kernel::{
    Backend, CacheStore, ClientFailure, FailureCode, Fallible, LogEvent, Logger, RecoveryKind,
    ServerId, SyncCursor, SyncDomain, SyncRequest,
};

/// Default items requested per sync domain page.
pub const DEFAULT_SYNC_PAGE_LIMIT: usize = 500;
/// Maximum consecutive `reset_required` cycles allowed per domain in one sync run.
pub const DEFAULT_MAX_RESETS_PER_DOMAIN: u32 = 2;
/// Maximum total sync requests allowed in one sync run.
pub const DEFAULT_MAX_SYNC_PAGES: usize = 10_000;

/// Failure codes owned by `timbre-client-core` sync orchestration.
pub mod failures {
    use super::FailureCode;

    /// A domain requested `reset_required` more times than the loop guard allows.
    pub const SYNC_RESET_LOOP: FailureCode = FailureCode::new("core.sync_reset_loop");
    /// Sync exceeded the maximum page budget without completing.
    pub const SYNC_PAGE_LIMIT: FailureCode = FailureCode::new("core.sync_page_limit");
    /// Server reported `has_more = true` while failing to advance its sync cursor.
    pub const SYNC_STALLED_CURSOR: FailureCode = FailureCode::new("core.sync_stalled_cursor");
}

/// Structured log events emitted by `SyncCoordinator`.
pub mod log_events {
    use super::LogEvent;

    /// A multi-domain sync pass started.
    pub const SYNC_STARTED: LogEvent = LogEvent::new("core.sync_started");
    /// A domain wiped local mirror state after `reset_required`.
    pub const SYNC_DOMAIN_RESET: LogEvent = LogEvent::new("core.sync_domain_reset");
    /// A multi-domain sync pass finished cleanly.
    pub const SYNC_COMPLETED: LogEvent = LogEvent::new("core.sync_completed");
}

/// Tunable bounds for [`SyncCoordinator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncConfig {
    /// Page size sent in `GET /api/v1/sync?limit=...`.
    pub page_limit: usize,
    /// Maximum `reset_required` restarts allowed per domain within one run.
    pub max_resets_per_domain: u32,
    /// Maximum HTTP sync round-trips allowed within one run.
    pub max_pages: usize,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            page_limit: DEFAULT_SYNC_PAGE_LIMIT,
            max_resets_per_domain: DEFAULT_MAX_RESETS_PER_DOMAIN,
            max_pages: DEFAULT_MAX_SYNC_PAGES,
        }
    }
}

/// Summary returned by [`SyncCoordinator::sync_all`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncReport {
    /// Number of catalog pages applied.
    pub catalog_pages: usize,
    /// Number of playlist pages applied.
    pub playlist_pages: usize,
    /// Number of activity pages applied.
    pub activity_pages: usize,
    /// Number of `reset_required` domain wipes executed.
    pub domain_resets: u32,
    /// Number of playlists hydrated via `Backend::playlist`.
    pub playlists_hydrated: usize,
    /// Number of deleted catalog tracks pruned from local playlists/queue/offline state.
    pub tracks_pruned: usize,
    /// Number of committed offline bundles newly flagged stale due to changed `validator`.
    pub offline_marked_stale: usize,
    /// Final committed catalog cursor.
    pub catalog_cursor: SyncCursor,
    /// Final committed playlists cursor.
    pub playlists_cursor: SyncCursor,
    /// Final committed activity cursor.
    pub activity_cursor: SyncCursor,
}

/// Pure multi-domain sync state machine driving bootstrap, incremental deltas,
/// `reset_required` recovery, playlist hydration, track-deletion pruning, and
/// offline `validator` staleness tracking.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyncCoordinator {
    config: SyncConfig,
}

impl SyncCoordinator {
    /// Construct a sync coordinator with custom bounds.
    pub const fn new(config: SyncConfig) -> Self {
        Self { config }
    }

    /// Synchronize catalog, playlists, and activity for `server` until all
    /// available domains report `has_more == false`, then hydrate any stale
    /// playlists and prune catalog deletions.
    ///
    /// # Errors
    /// Propagates backend or storage failures, or returns a loop-guard failure
    /// if the server triggers repeated resets or stalls pagination.
    pub fn sync_all(
        &self,
        server: &ServerId,
        backend: &dyn Backend,
        cache: &dyn CacheStore,
        logger: &dyn Logger,
    ) -> Fallible<SyncReport> {
        let mut catalog = DomainState::new(
            SyncDomain::Catalog,
            cache.sync_cursor(server, SyncDomain::Catalog)?,
        );
        let mut playlists = DomainState::new(
            SyncDomain::Playlists,
            cache.sync_cursor(server, SyncDomain::Playlists)?,
        );
        let mut activity = DomainState::new(
            SyncDomain::Activity,
            cache.sync_cursor(server, SyncDomain::Activity)?,
        );
        let mut run = SyncRun::new(server, cache, logger, self.config);
        run.emit_started(&catalog, &playlists, &activity);

        let limit = self.config.page_limit.max(1);
        let mut rounds = 0usize;
        while catalog.pending || playlists.pending || activity.pending {
            rounds = rounds.saturating_add(1);
            if rounds > self.config.max_pages {
                return Err(Box::new(ClientFailure::new(
                    failures::SYNC_PAGE_LIMIT,
                    RecoveryKind::Internal,
                    "Sync exceeded the maximum page limit before completing.",
                )));
            }
            let req = SyncRequest {
                catalog_since: catalog.request_cursor(),
                playlists_since: playlists.request_cursor(),
                activity_since: activity.request_cursor(),
                limit,
            };
            let resp = backend.sync(&req)?;
            run.apply_catalog(&mut catalog, resp.catalog)?;
            run.apply_playlists(&mut playlists, resp.playlists)?;
            run.apply_activity(&mut activity, resp.activity)?;
        }
        run.finish(backend, &catalog, &playlists, &activity)
    }
}
