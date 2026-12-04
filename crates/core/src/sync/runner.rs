//! Per-domain sync state progression, reset handling, hydration, and pruning.

use super::{SyncConfig, SyncReport, failures, log_events};
use std::collections::BTreeSet;
use timbre_client_kernel::{
    ActivitySyncPage, Backend, CacheStore, CatalogEntityKind, CatalogSyncPage, ClientFailure,
    Fallible, Level, LogValue, Logger, PlaylistSyncPage, RecoveryKind, ServerId, SyncCursor,
    SyncDomain, Track, TrackId,
};

#[derive(Clone, Copy)]
pub(super) struct DomainState {
    pub(super) domain: SyncDomain,
    pub(super) cursor: SyncCursor,
    pub(super) pending: bool,
    pub(super) resets: u32,
    pub(super) pages_applied: usize,
}

impl DomainState {
    pub(super) fn new(domain: SyncDomain, cursor: SyncCursor) -> Self {
        Self {
            domain,
            cursor,
            pending: true,
            resets: 0,
            pages_applied: 0,
        }
    }

    pub(super) fn request_cursor(&self) -> Option<SyncCursor> {
        self.pending.then_some(self.cursor)
    }

    fn advance(&mut self, next_cursor: SyncCursor, has_more: bool) -> Fallible {
        if has_more && next_cursor == self.cursor {
            return Err(Box::new(
                ClientFailure::new(
                    failures::SYNC_STALLED_CURSOR,
                    RecoveryKind::Internal,
                    "Sync stalled because the server did not advance its cursor.",
                )
                .with_detail(format!(
                    "domain={} cursor={}",
                    self.domain.as_str(),
                    next_cursor.encode()
                )),
            ));
        }
        self.cursor = next_cursor;
        self.pending = has_more;
        self.pages_applied = self.pages_applied.saturating_add(1);
        Ok(())
    }

    fn reset(&mut self, run: &mut SyncRun<'_>) -> Fallible {
        self.resets = self.resets.saturating_add(1);
        if self.resets > run.config.max_resets_per_domain {
            return Err(Box::new(
                ClientFailure::new(
                    failures::SYNC_RESET_LOOP,
                    RecoveryKind::Internal,
                    "Server repeatedly requested a full sync reset.",
                )
                .with_detail(format!(
                    "server={} domain={} resets={}",
                    run.server.as_str(),
                    self.domain.as_str(),
                    self.resets
                )),
            ));
        }
        run.cache.reset_domain(run.server, self.domain)?;
        self.cursor = SyncCursor::START;
        self.pending = true;
        run.domain_resets = run.domain_resets.saturating_add(1);
        if run
            .logger
            .enabled(Level::Warn, log_events::SYNC_DOMAIN_RESET)
        {
            run.logger.emit(
                Level::Warn,
                log_events::SYNC_DOMAIN_RESET,
                &[
                    ("server", run.server.as_str().log_value()),
                    ("domain", self.domain.as_str().log_value()),
                    ("attempt", self.resets.log_value()),
                ],
            );
        }
        Ok(())
    }
}

pub(super) struct SyncRun<'a> {
    server: &'a ServerId,
    cache: &'a dyn CacheStore,
    logger: &'a dyn Logger,
    config: SyncConfig,
    deleted_tracks: BTreeSet<TrackId>,
    offline_marked_stale: usize,
    domain_resets: u32,
}

impl<'a> SyncRun<'a> {
    pub(super) fn new(
        server: &'a ServerId,
        cache: &'a dyn CacheStore,
        logger: &'a dyn Logger,
        config: SyncConfig,
    ) -> Self {
        Self {
            server,
            cache,
            logger,
            config,
            deleted_tracks: BTreeSet::new(),
            offline_marked_stale: 0,
            domain_resets: 0,
        }
    }

    pub(super) fn emit_started(
        &self,
        catalog: &DomainState,
        playlists: &DomainState,
        activity: &DomainState,
    ) {
        if self.logger.enabled(Level::Info, log_events::SYNC_STARTED) {
            let cat = catalog.cursor.encode();
            let pl = playlists.cursor.encode();
            let act = activity.cursor.encode();
            self.logger.emit(
                Level::Info,
                log_events::SYNC_STARTED,
                &[
                    ("server", self.server.as_str().log_value()),
                    ("catalog_since", cat.as_str().log_value()),
                    ("playlists_since", pl.as_str().log_value()),
                    ("activity_since", act.as_str().log_value()),
                ],
            );
        }
    }

    pub(super) fn apply_catalog(
        &mut self,
        state: &mut DomainState,
        page: Option<CatalogSyncPage>,
    ) -> Fallible {
        if !state.pending {
            return Ok(());
        }
        match page {
            Some(page) if page.reset_required => state.reset(self)?,
            Some(page) => {
                let flagged = flag_changed_validators(self.server, self.cache, &page.tracks)?;
                self.offline_marked_stale = self.offline_marked_stale.saturating_add(flagged);
                for tomb in &page.tombstones {
                    if tomb.kind == CatalogEntityKind::Track
                        && let Ok(track_id) = TrackId::new(tomb.id.clone())
                    {
                        self.deleted_tracks.insert(track_id);
                    }
                }
                self.cache.apply_catalog_sync(self.server, &page)?;
                state.advance(page.next_cursor, page.has_more)?;
            }
            None => state.pending = false,
        }
        Ok(())
    }

    pub(super) fn apply_playlists(
        &mut self,
        state: &mut DomainState,
        page: Option<PlaylistSyncPage>,
    ) -> Fallible {
        if !state.pending {
            return Ok(());
        }
        match page {
            Some(page) if page.reset_required => {
                state.reset(self)?;
            }
            Some(page) => {
                self.cache.apply_playlists_sync(self.server, &page)?;
                state.advance(page.next_cursor, page.has_more)?;
            }
            None => state.pending = false,
        }
        Ok(())
    }

    pub(super) fn apply_activity(
        &mut self,
        state: &mut DomainState,
        page: Option<ActivitySyncPage>,
    ) -> Fallible {
        if !state.pending {
            return Ok(());
        }
        match page {
            Some(page) if page.reset_required => state.reset(self)?,
            Some(page) => {
                self.cache.apply_activity_sync(self.server, &page)?;
                state.advance(page.next_cursor, page.has_more)?;
            }
            None => state.pending = false,
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        backend: &dyn Backend,
        catalog: &DomainState,
        playlists: &DomainState,
        activity: &DomainState,
    ) -> Fallible<SyncReport> {
        let pruned: Vec<TrackId> = self.deleted_tracks.into_iter().collect();
        if !pruned.is_empty() {
            self.cache.prune_deleted_tracks(self.server, &pruned)?;
        }
        let unhydrated = self.cache.unhydrated_playlists(self.server)?;
        let mut playlists_hydrated = 0usize;
        for playlist_id in unhydrated {
            match backend.playlist(&playlist_id) {
                Ok(hydrated) => {
                    self.cache.save_hydrated_playlist(self.server, &hydrated)?;
                    playlists_hydrated = playlists_hydrated.saturating_add(1);
                }
                Err(err) if err.recovery == RecoveryKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        let report = SyncReport {
            catalog_pages: catalog.pages_applied,
            playlist_pages: playlists.pages_applied,
            activity_pages: activity.pages_applied,
            domain_resets: self.domain_resets,
            playlists_hydrated,
            tracks_pruned: pruned.len(),
            offline_marked_stale: self.offline_marked_stale,
            catalog_cursor: catalog.cursor,
            playlists_cursor: playlists.cursor,
            activity_cursor: activity.cursor,
        };
        if self.logger.enabled(Level::Info, log_events::SYNC_COMPLETED) {
            self.logger.emit(
                Level::Info,
                log_events::SYNC_COMPLETED,
                &[
                    ("server", self.server.as_str().log_value()),
                    ("catalog_pages", report.catalog_pages.log_value()),
                    ("playlist_pages", report.playlist_pages.log_value()),
                    ("activity_pages", report.activity_pages.log_value()),
                    ("playlists_hydrated", report.playlists_hydrated.log_value()),
                    ("tracks_pruned", report.tracks_pruned.log_value()),
                    (
                        "offline_marked_stale",
                        report.offline_marked_stale.log_value(),
                    ),
                ],
            );
        }
        Ok(report)
    }
}

fn flag_changed_validators(
    server: &ServerId,
    cache: &dyn CacheStore,
    tracks: &[Track],
) -> Fallible<usize> {
    let mut marked = 0usize;
    for track in tracks {
        if let Some(bundle) = cache.offline_bundle(server, &track.id)?
            && !bundle.stale
            && bundle.validator != track.validator
        {
            cache.mark_offline_stale(server, &track.id)?;
            marked = marked.saturating_add(1);
        }
    }
    Ok(marked)
}
