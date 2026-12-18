//! Background per-provider library synchronization into SQLite v4.

use crate::events::log_events;
use crate::host::{DesktopHost, now_ms};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    Backend, Fallible, Level, LogValue, Logger, PageQuery, ProviderCatalog, ProviderCollectionKind,
    ProviderHealth, ProviderStatus, ServerId,
};
use timbre_edge_storage::SqliteStorage;

/// Page size requested when synchronizing each provider collection kind.
pub(crate) const PROVIDER_LIBRARY_PAGE_LIMIT: usize = 200;
/// Periodic background sync interval (30 minutes).
pub(crate) const PROVIDER_LIBRARY_SYNC_INTERVAL_MS: u64 = 30 * 60 * 1000;
const MAX_PROVIDER_PAGES: usize = 500;

const ALL_KINDS: [ProviderCollectionKind; 4] = [
    ProviderCollectionKind::Playlists,
    ProviderCollectionKind::LikedTracks,
    ProviderCollectionKind::SavedAlbums,
    ProviderCollectionKind::FollowedArtists,
];

/// Whether `status` should have its personal library synchronized.
///
/// Anonymous providers (`account_linked == false`) have no personal library.
pub(crate) fn is_library_sync_candidate(status: &ProviderStatus) -> bool {
    status.account_linked
        && status.health == ProviderHealth::Ready
        && !status.is_circuit_degraded()
        && status.has_capability(capability::TYPED_COLLECTIONS)
}

/// Page all four collection kinds sequentially for one provider into SQLite.
///
/// Stops on the first error so any previously committed rows remain intact.
pub(crate) fn sync_one_provider(
    storage: &SqliteStorage,
    server_id: &ServerId,
    backend: &dyn ProviderCatalog,
    provider: &str,
) -> Fallible<usize> {
    let mut total_items = 0usize;
    let started_ms = now_ms();
    for kind in ALL_KINDS {
        total_items = total_items.saturating_add(sync_one_kind(
            storage, server_id, backend, provider, kind, started_ms,
        )?);
    }
    Ok(total_items)
}

fn sync_one_kind(
    storage: &SqliteStorage,
    server_id: &ServerId,
    backend: &dyn ProviderCatalog,
    provider: &str,
    kind: ProviderCollectionKind,
    fetched_at_ms: u64,
) -> Fallible<usize> {
    let generation = storage.begin_provider_library_generation(server_id, provider, kind)?;
    let mut cursor: Option<String> = None;
    let mut seen_cursors: HashSet<String> = HashSet::new();
    let mut position = 0usize;

    for _ in 0..MAX_PROVIDER_PAGES {
        let query = PageQuery {
            cursor: cursor.clone(),
            limit: Some(PROVIDER_LIBRARY_PAGE_LIMIT),
            ..PageQuery::default()
        };
        let page = backend.provider_collections_of(provider, kind, &query)?;
        let count = page.items.len();
        if count > 0 {
            storage.put_provider_library_page(
                server_id,
                provider,
                kind,
                generation,
                position,
                &page.items,
            )?;
            position = position.saturating_add(count);
        }
        if !page.has_more || count == 0 {
            break;
        }
        let Some(next) = page.next_cursor.filter(|c| !c.is_empty()) else {
            break;
        };
        if !seen_cursors.insert(next.clone()) {
            break;
        }
        cursor = Some(next);
    }

    storage.commit_provider_library_generation(
        server_id,
        provider,
        kind,
        generation,
        fetched_at_ms,
    )?;
    Ok(position)
}

/// Spawn one background thread per eligible provider to refresh its library.
pub(crate) fn spawn_providers_sync(
    storage: &Arc<SqliteStorage>,
    server_id: &ServerId,
    backend: &Arc<TimbreApiBackend>,
    providers: Vec<ProviderStatus>,
    logger: &Arc<dyn Logger>,
) {
    for status in providers {
        if !is_library_sync_candidate(&status) {
            continue;
        }
        let st = Arc::clone(storage);
        let srv = server_id.clone();
        let api = Arc::clone(backend);
        let log = Arc::clone(logger);
        let pid = status.id;
        let _ = std::thread::Builder::new()
            .name(format!("timbre-plib-{pid}"))
            .spawn(
                move || match sync_one_provider(&st, &srv, api.as_ref(), &pid) {
                    Ok(items) => {
                        log.emit(
                            Level::Info,
                            log_events::PROVIDER_SYNC,
                            &[
                                ("provider", pid.as_str().log_value()),
                                (
                                    "items",
                                    u64::try_from(items).unwrap_or(u64::MAX).log_value(),
                                ),
                            ],
                        );
                    }
                    Err(err) => {
                        log.emit(
                            Level::Warn,
                            log_events::PROVIDER_SYNC,
                            &[
                                ("provider", pid.as_str().log_value()),
                                ("code", err.code.as_str().log_value()),
                            ],
                        );
                    }
                },
            );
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
        let storage = Arc::clone(&self.storage);
        let logger = Arc::clone(&self.logger);
        let _ = std::thread::Builder::new()
            .name("timbre-plib-list".to_owned())
            .spawn(move || {
                if let Ok(providers) = backend.providers() {
                    spawn_providers_sync(&storage, &server_id, &backend, providers, &logger);
                }
            });
    }

    /// Launch a library sync pass for a single provider after linking its account.
    pub(crate) fn spawn_single_provider_library_sync(&self, status: ProviderStatus) {
        if !is_library_sync_candidate(&status) || self.shutdown_done.load(Ordering::Acquire) {
            return;
        }
        let Ok((server_id, backend)) = self.require_online_backend() else {
            return;
        };
        spawn_providers_sync(
            &self.storage,
            &server_id,
            &backend,
            vec![status],
            &self.logger,
        );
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
        let sections = backend.mix_feed()?;
        let _ = self
            .storage
            .store_mix_sections(&server_id, &sections, now_ms());
        Ok(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::time::{SystemTime, UNIX_EPOCH};
    use timbre_client_kernel::{
        ClientFailure, Delivery, EntityKind, EntityMetadata, Page, ProviderItem, RecoveryKind,
    };

    struct MockCatalog {
        fail_kind: Option<ProviderCollectionKind>,
        calls: RefCell<Vec<(ProviderCollectionKind, Option<String>)>>,
    }

    impl ProviderCatalog for MockCatalog {
        fn provider_collections_of(
            &self,
            provider: &str,
            kind: ProviderCollectionKind,
            page: &PageQuery,
        ) -> Fallible<Page<ProviderItem>> {
            self.calls.borrow_mut().push((kind, page.cursor.clone()));
            if self.fail_kind == Some(kind) {
                return Err(Box::new(ClientFailure::new(
                    crate::events::failures::UNEXPECTED_REPLY,
                    RecoveryKind::ServerUnreachable,
                    "boom",
                )));
            }
            let (id, more, next_cursor) = match page.cursor.as_deref() {
                None => (
                    format!("{provider}~{}.1", kind.as_str()),
                    true,
                    Some("p2".to_owned()),
                ),
                Some("p2") => (format!("{provider}~{}.2", kind.as_str()), false, None),
                _ => (format!("{provider}~extra"), false, None),
            };
            Ok(Page {
                items: vec![ProviderItem {
                    id,
                    kind: EntityKind::Track,
                    title: "Item".to_owned(),
                    artists: Vec::new(),
                    album_ref: None,
                    album_name: None,
                    duration_ms: None,
                    isrc: None,
                    art_id: None,
                    explicit: None,
                    track_number: None,
                    disc_number: None,
                    year: None,
                    delivery: Delivery::Bytes,
                    playable_formats: Vec::new(),
                    provider_liked: None,
                    region: None,
                    meta: EntityMetadata::default(),
                }],
                offset: 0,
                limit: page.limit.unwrap_or(200),
                has_more: more,
                next_cursor,
            })
        }
    }

    #[test]
    fn sync_pages_all_four_kinds_and_stops_on_first_error_keeping_rows() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("timbre_plib_sync_{}_{nanos}", std::process::id()));
        let storage = SqliteStorage::open(&dir).unwrap();
        let server = ServerId::new("srv_sync").unwrap();

        let ok_mock = MockCatalog {
            fail_kind: None,
            calls: RefCell::new(Vec::new()),
        };
        let count = sync_one_provider(&storage, &server, &ok_mock, "tidal").unwrap();
        assert_eq!(count, 8);
        assert_eq!(
            storage
                .list_provider_library_items(&server, ProviderCollectionKind::LikedTracks)
                .unwrap()
                .len(),
            2
        );

        let fail_mock = MockCatalog {
            fail_kind: Some(ProviderCollectionKind::SavedAlbums),
            calls: RefCell::new(Vec::new()),
        };
        assert!(sync_one_provider(&storage, &server, &fail_mock, "tidal").is_err());
        // Must have stopped on SavedAlbums and NOT called FollowedArtists.
        assert!(
            fail_mock
                .calls
                .borrow()
                .iter()
                .all(|(k, _)| *k != ProviderCollectionKind::FollowedArtists)
        );
        // Existing rows from the prior complete pass remain intact.
        assert_eq!(
            storage
                .list_provider_library_items(&server, ProviderCollectionKind::SavedAlbums)
                .unwrap()
                .len(),
            2
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
