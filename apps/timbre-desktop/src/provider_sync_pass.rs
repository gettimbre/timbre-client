//! One pass over the four collections of a provider's library.

use crate::events::failures;
use crate::host::now_ms;
use crate::provider_sync_flight::LibrarySyncs;
use std::collections::HashSet;
use timbre_client_kernel::{
    Fallible, PageQuery, ProviderCatalog, ProviderCollectionKind, ServerId,
};
use timbre_edge_storage::SqliteStorage;

/// Page size requested when synchronizing each provider collection kind.
pub(crate) const PROVIDER_LIBRARY_PAGE_LIMIT: usize = 200;
const MAX_PROVIDER_PAGES: usize = 500;

const ALL_KINDS: [ProviderCollectionKind; 4] = [
    ProviderCollectionKind::Playlists,
    ProviderCollectionKind::LikedTracks,
    ProviderCollectionKind::SavedAlbums,
    ProviderCollectionKind::FollowedArtists,
];

/// Page all four collection kinds sequentially for one provider into SQLite.
///
/// Stops on the first error so any previously committed rows remain intact.
pub(crate) fn sync_one_provider(
    storage: &SqliteStorage,
    server_id: &ServerId,
    backend: &dyn ProviderCatalog,
    provider: &str,
    syncs: &LibrarySyncs,
) -> Fallible<usize> {
    let mut total_items = 0usize;
    let started_ms = now_ms();
    for kind in ALL_KINDS {
        let pass = KindPass {
            storage,
            server_id,
            backend,
            provider,
            syncs,
            kind,
        };
        total_items = total_items.saturating_add(pass.run(started_ms)?);
        syncs.rows_changed();
    }
    Ok(total_items)
}

struct KindPass<'a> {
    storage: &'a SqliteStorage,
    server_id: &'a ServerId,
    backend: &'a dyn ProviderCatalog,
    provider: &'a str,
    syncs: &'a LibrarySyncs,
    kind: ProviderCollectionKind,
}

impl KindPass<'_> {
    /// Commits only after the last page: the commit deletes every row the pass
    /// has not seen.
    fn run(&self, fetched_at_ms: u64) -> Fallible<usize> {
        let (server, provider, kind) = (self.server_id, self.provider, self.kind);
        let generation = self
            .storage
            .begin_provider_library_generation(server, provider, kind)?;
        let mut cursor: Option<String> = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        let mut position = 0usize;

        for _ in 0..MAX_PROVIDER_PAGES {
            let query = PageQuery {
                cursor: cursor.clone(),
                limit: Some(PROVIDER_LIBRARY_PAGE_LIMIT),
                ..PageQuery::default()
            };
            let page = self
                .backend
                .provider_collections_of(provider, kind, &query)?;
            if self.syncs.is_cancelled(server, provider) {
                return Err(failures::sync_incomplete("account changed"));
            }
            self.storage.put_provider_library_page(
                server,
                provider,
                kind,
                generation,
                position,
                &page.items,
            )?;
            position = position.saturating_add(page.items.len());
            if !page.has_more {
                self.storage.commit_provider_library_generation(
                    server,
                    provider,
                    kind,
                    generation,
                    fetched_at_ms,
                )?;
                return Ok(position);
            }
            let next = page
                .next_cursor
                .filter(|c| !c.is_empty() && seen_cursors.insert(c.clone()))
                .ok_or_else(|| failures::sync_incomplete("missing or repeated cursor"))?;
            cursor = Some(next);
        }
        Err(failures::sync_incomplete("too many pages"))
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
        last_page_missing: bool,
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
                Some("p2") if self.last_page_missing => {
                    (format!("{provider}~{}.1", kind.as_str()), true, None)
                }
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
            last_page_missing: false,
            calls: RefCell::new(Vec::new()),
        };
        let syncs = LibrarySyncs::default();
        let count = sync_one_provider(&storage, &server, &ok_mock, "tidal", &syncs).unwrap();
        assert_eq!(count, 8);
        assert_eq!(syncs.revision(), 4);
        assert_eq!(
            storage
                .list_provider_library_items(&server, ProviderCollectionKind::LikedTracks)
                .unwrap()
                .len(),
            2
        );

        let fail_mock = MockCatalog {
            fail_kind: Some(ProviderCollectionKind::SavedAlbums),
            last_page_missing: false,
            calls: RefCell::new(Vec::new()),
        };
        assert!(sync_one_provider(&storage, &server, &fail_mock, "tidal", &syncs).is_err());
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

        // A listing that stops halfway must not delete what it did not reach.
        let cut_mock = MockCatalog {
            fail_kind: None,
            last_page_missing: true,
            calls: RefCell::new(Vec::new()),
        };
        assert!(sync_one_provider(&storage, &server, &cut_mock, "tidal", &syncs).is_err());
        let playlists = storage
            .list_provider_library_items(&server, ProviderCollectionKind::Playlists)
            .unwrap();
        assert_eq!(playlists.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
