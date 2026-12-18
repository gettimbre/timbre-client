//! External provider operations, federated entity reads, optimistic item
//! snapshots, and remote playlist additions for `DesktopHost`.

use crate::host::DesktopHost;
use std::sync::PoisonError;
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{
    AutoRadioBatch, AutoRadioRequest, Backend, CacheStore, ConfigUpdate, EntityKind, Fallible,
    FederatedEntity, LinkCompletion, LinkPoll, LinkStart, MixSection, Page, PageQuery, PlaylistId,
    PlaylistSummary, PlaylistUpdate, ProviderAlbumPage, ProviderArtistPage, ProviderCatalog,
    ProviderCollectionKind, ProviderConfig, ProviderItem, ProviderSearchPage, ProviderSetupPort,
    ProviderStatus, ServerId, StationBatch, StationRequest, Track, TrackId, UnifiedSearchResponse,
    unavailable_track_stub,
};
use timbre_ui_gpui::host::{CachedMixFeed, ProviderHost};

impl DesktopHost {
    fn session_provider_caps(&self) -> (bool, bool) {
        let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
        guard
            .as_ref()
            .map_or((false, false), |a| (a.has_entities, a.has_providers))
    }

    pub(crate) fn resolve_remote_track_fallback(
        &self,
        server_id: &ServerId,
        backend_opt: Option<&TimbreApiBackend>,
        track_id: &TrackId,
    ) -> Option<Track> {
        let (has_entities, _) = self.session_provider_caps();
        if let Some(backend) = backend_opt
            && has_entities
            && let Ok(entities) =
                backend.entities_batch(EntityKind::Track, &[track_id.as_str().to_owned()])
            && let Some(entity) = entities.into_iter().next()
        {
            let _ = self.storage.upsert_federated_entity(server_id, &entity);
            if let Some(track) = entity.to_track() {
                return Some(track);
            }
        }
        None
    }

    pub(crate) fn resolve_playlist_track(&self, track_id: &TrackId) -> Fallible<Option<Track>> {
        if let Some(track) = self.track_by_id_impl(track_id)? {
            return Ok(Some(track));
        }
        if track_id.is_remote() {
            return Ok(Some(unavailable_track_stub(track_id)));
        }
        Ok(None)
    }
}

impl ProviderHost for DesktopHost {
    fn list_providers(&self) -> Fallible<Vec<ProviderStatus>> {
        let (_, has_providers) = self.session_provider_caps();
        if !has_providers {
            return Ok(Vec::new());
        }
        let (_, backend_opt) = self.active_backend()?;
        let Some(backend) = backend_opt else {
            return Ok(Vec::new());
        };
        backend.providers()
    }

    fn begin_provider_link(&self, provider: &str, method: Option<&str>) -> Fallible<LinkStart> {
        let (_, backend) = self.require_online_backend()?;
        backend.begin_provider_link(provider, method)
    }

    fn complete_provider_link(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        let (server_id, backend) = self.require_online_backend()?;
        let status = backend.complete_provider_link(provider, completion)?;
        self.account_epochs.account_changed(&server_id, provider);
        self.spawn_single_provider_library_sync(&status);
        Ok(status)
    }

    fn provider_config(&self, provider: &str) -> Fallible<ProviderConfig> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_config(provider)
    }

    fn put_provider_config(
        &self,
        provider: &str,
        update: &ConfigUpdate,
    ) -> Fallible<ProviderConfig> {
        let (_, backend) = self.require_online_backend()?;
        backend.put_provider_config(provider, update)
    }

    fn delete_provider_config_key(&self, provider: &str, key: &str) -> Fallible<ProviderConfig> {
        let (_, backend) = self.require_online_backend()?;
        backend.delete_provider_config_key(provider, key)
    }

    fn set_provider_enabled(&self, provider: &str, enabled: bool) -> Fallible<ProviderConfig> {
        let (_, backend) = self.require_online_backend()?;
        backend.set_provider_enabled(provider, enabled)
    }

    fn start_provider_auth(
        &self,
        provider: &str,
        method: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> Fallible<LinkStart> {
        let (_, backend) = self.require_online_backend()?;
        backend.start_provider_auth(provider, method, redirect_uri)
    }

    fn poll_provider_auth(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<LinkPoll> {
        let (server_id, backend) = self.require_online_backend()?;
        let poll = backend.poll_provider_auth(provider, completion)?;
        if let LinkPoll::Linked(status) = &poll {
            self.account_epochs.account_changed(&server_id, provider);
            self.spawn_single_provider_library_sync(status);
        }
        Ok(poll)
    }

    fn unlink_provider(&self, provider: &str) -> Fallible {
        let (server_id, backend) = self.require_online_backend()?;
        backend.unlink_provider(provider)?;
        self.forget_provider_account(&server_id, provider);
        Ok(())
    }

    fn unified_search(
        &self,
        query: &str,
        source: Option<&str>,
        limit: usize,
    ) -> Fallible<UnifiedSearchResponse> {
        let (_, backend) = self.require_online_backend()?;
        backend.unified_search(query, source, limit)
    }

    fn provider_search(
        &self,
        provider: &str,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_search(provider, query, limit, offset)
    }

    fn provider_collections(
        &self,
        provider: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_collections(provider, page)
    }

    fn provider_collections_of(
        &self,
        provider: &str,
        kind: ProviderCollectionKind,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_collections_of(provider, kind, page)
    }

    fn provider_collection_items(
        &self,
        provider: &str,
        collection_id: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_collection_items(provider, collection_id, page)
    }

    fn list_federated_entities(&self) -> Fallible<Vec<FederatedEntity>> {
        let server_id = self.active_server_id()?;
        self.storage
            .list_federated_entities(&server_id, EntityKind::Track)
    }

    fn library_items(&self, kind: ProviderCollectionKind) -> Fallible<Vec<ProviderItem>> {
        let server_id = self.active_server_id()?;
        self.storage.list_provider_library_items(&server_id, kind)
    }

    fn library_revision(&self) -> u64 {
        self.library_syncs.revision()
    }

    fn stored_mixes(&self) -> Fallible<CachedMixFeed> {
        self.stored_mixes_impl()
    }

    fn refresh_mixes(&self) -> Fallible<Vec<MixSection>> {
        self.refresh_mixes_impl()
    }

    fn sync_provider_libraries(&self) {
        self.spawn_provider_library_sync_all();
    }

    fn sync_provider_libraries_if_due(&self) {
        self.sync_provider_libraries_if_due_impl();
    }

    fn remember_provider_item(&self, item: &ProviderItem) -> Fallible {
        let server_id = self.active_server_id()?;
        self.storage
            .upsert_federated_entity(&server_id, &item.to_federated_entity())
    }

    fn add_track_to_playlist(
        &self,
        playlist_id: &PlaylistId,
        track_id: &TrackId,
    ) -> Fallible<PlaylistSummary> {
        let (server_id, backend) = self.require_online_backend()?;
        let expected_updated_at_ms = match self.storage.playlist(&server_id, playlist_id)? {
            Some(pl) => pl.summary.updated_at_ms,
            None => backend.playlist(playlist_id)?.summary.updated_at_ms,
        };
        let summary = backend.update_playlist(
            playlist_id,
            &PlaylistUpdate {
                add_track_ids: Some(vec![track_id.clone()]),
                expected_updated_at_ms: Some(expected_updated_at_ms),
                ..PlaylistUpdate::default()
            },
        )?;
        if let Ok(hydrated) = backend.playlist(playlist_id) {
            let _ = self.storage.save_hydrated_playlist(&server_id, &hydrated);
        }
        Ok(summary)
    }

    fn provider_album(&self, provider: &str, album_id: &str) -> Fallible<ProviderAlbumPage> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_album(provider, album_id)
    }

    fn provider_artist(&self, provider: &str, artist_id: &str) -> Fallible<ProviderArtistPage> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_artist(provider, artist_id)
    }

    fn provider_related(
        &self,
        provider: &str,
        item_id: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_related(provider, item_id, page)
    }

    fn provider_station(&self, provider: &str, request: &StationRequest) -> Fallible<StationBatch> {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_station(provider, request)
    }

    fn auto_radio(&self, request: &AutoRadioRequest) -> Fallible<AutoRadioBatch> {
        let (_, backend) = self.require_online_backend()?;
        backend.auto_radio(request)
    }

    fn provider_set_like(
        &self,
        provider: &str,
        item_id: &str,
        kind: EntityKind,
        liked: bool,
    ) -> Fallible {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_set_like(provider, item_id, kind, liked)
    }

    fn provider_playlist_tracks(
        &self,
        provider: &str,
        playlist_id: &str,
        track_ids: &[String],
        add: bool,
    ) -> Fallible {
        let (_, backend) = self.require_online_backend()?;
        backend.provider_playlist_tracks(provider, playlist_id, track_ids, add)
    }
}

#[cfg(test)]
mod tests {
    use crate::host_browse::{collect_folder_detail, collect_folder_roots};
    use timbre_client_kernel::{Folder, FolderEntry, FolderId, LibraryRoot, Page, PageQuery};

    fn root(i: usize) -> LibraryRoot {
        LibraryRoot {
            id: format!("root-{i}"),
            folder_id: FolderId::new(format!("fld-{i}")).expect("folder id"),
            name: format!("Root {i}"),
        }
    }

    fn folder_page(items: Vec<FolderEntry>, has_more: bool, next_cursor: Option<&str>) -> Folder {
        Folder {
            id: FolderId::new("fld-big").expect("folder id"),
            root_id: "root-0".to_owned(),
            parent_id: None,
            name: "Big Folder".to_owned(),
            relative_path: "big".to_owned(),
            version: 1,
            children: Page {
                limit: items.len(),
                items,
                offset: 0,
                has_more,
                next_cursor: next_cursor.map(str::to_owned),
            },
        }
    }

    fn root_page(
        items: Vec<LibraryRoot>,
        offset: usize,
        has_more: bool,
        cursor: Option<&str>,
    ) -> Page<LibraryRoot> {
        Page {
            limit: items.len(),
            items,
            offset,
            has_more,
            next_cursor: cursor.map(str::to_owned),
        }
    }

    #[test]
    fn folder_pagination_collects_all_pages_and_stops_on_cyclic_cursors() {
        let mut root_calls = 0usize;
        let roots = collect_folder_roots(|q: &PageQuery| {
            root_calls += 1;
            match q.cursor.as_deref() {
                None => Ok(root_page(vec![root(1), root(2)], 0, true, Some("c1"))),
                Some("c1") => Ok(root_page(vec![root(3)], 2, false, None)),
                _ => unreachable!("unexpected cursor"),
            }
        })
        .expect("collect roots");
        assert_eq!(root_calls, 2);
        assert_eq!(roots.len(), 3);

        let mut detail_calls = 0usize;
        let folder = collect_folder_detail(|q: &PageQuery| {
            detail_calls += 1;
            let (start, end, more, cursor) = match q.cursor.as_deref() {
                None => (0, 500, true, Some("p2")),
                Some("p2") => (500, 620, false, None),
                _ => unreachable!("unexpected cursor"),
            };
            let items = (start..end)
                .map(|i| FolderEntry::Folder {
                    id: FolderId::new(format!("child-{i}")).expect("child id"),
                    name: format!("Child {i}"),
                })
                .collect();
            Ok(folder_page(items, more, cursor))
        })
        .expect("collect folder detail");
        assert_eq!(detail_calls, 2);
        assert_eq!(folder.children.items.len(), 620);
        assert!(!folder.children.has_more);
        assert!(folder.children.next_cursor.is_none());

        let mut cyclic_calls = 0usize;
        let cyclic = collect_folder_roots(|_| {
            cyclic_calls += 1;
            Ok(root_page(vec![root(99)], 0, true, Some("stuck")))
        })
        .expect("cyclic guard");
        assert_eq!(cyclic_calls, 2);
        assert_eq!(cyclic.len(), 2);
    }
}
