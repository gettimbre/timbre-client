//! In-memory per-server fake `CacheStore` for `SyncCoordinator` tests.
#![allow(
    dead_code,
    reason = "shared fixture helpers across sync and sync_federation integration test targets"
)]

use super::lock;
use std::collections::BTreeMap;
use std::sync::Mutex;
use timbre_client_kernel::{
    ActivitySyncPage, Album, AlbumId, ArtId, Artist, ArtistId, CacheStore, CatalogEntityKind,
    CatalogSyncPage, EntityKind, EntitySyncPage, Fallible, FederatedEntity, OfflineBundleMeta,
    OutboxSnapshot, PlayQueue, Playlist, PlaylistId, PlaylistSummary, PlaylistSyncPage,
    SearchEntry, ServerId, SyncCursor, SyncDomain, Track, TrackId,
};

#[derive(Default)]
pub(crate) struct ServerState {
    pub(crate) cursors: BTreeMap<String, SyncCursor>,
    pub(crate) tracks: BTreeMap<TrackId, Track>,
    pub(crate) playlists: BTreeMap<PlaylistId, (PlaylistSummary, Option<u64>, Vec<TrackId>)>,
    pub(crate) play_queue: Option<PlayQueue>,
    pub(crate) offline: BTreeMap<TrackId, OfflineBundleMeta>,
    pub(crate) entities: BTreeMap<String, (u64, FederatedEntity)>,
    pub(crate) aliases: BTreeMap<String, String>,
    pub(crate) resets: Vec<SyncDomain>,
}

#[derive(Default)]
pub(crate) struct FakeCache {
    pub(crate) servers: Mutex<BTreeMap<ServerId, ServerState>>,
}

impl FakeCache {
    pub(crate) fn seed_offline(
        &self,
        server: &ServerId,
        track_id: TrackId,
        validator: Option<&str>,
    ) {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        state.offline.insert(
            track_id.clone(),
            OfflineBundleMeta {
                track_id,
                blob_sha256: "ab".repeat(32),
                bytes: 512,
                validator: validator.map(str::to_owned),
                artwork_id: None,
                lyrics: Vec::new(),
                stale: false,
                committed_at_ms: 100,
            },
        );
    }
}

impl CacheStore for FakeCache {
    fn sync_cursor(&self, server: &ServerId, domain: SyncDomain) -> Fallible<SyncCursor> {
        Ok(lock(&self.servers)
            .get(server)
            .and_then(|s| s.cursors.get(domain.as_str()))
            .copied()
            .unwrap_or(SyncCursor::START))
    }

    fn reset_domain(&self, server: &ServerId, domain: SyncDomain) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        state.resets.push(domain);
        state
            .cursors
            .insert(domain.as_str().to_owned(), SyncCursor::START);
        match domain {
            SyncDomain::Catalog => state.tracks.clear(),
            SyncDomain::Playlists => state.playlists.clear(),
            SyncDomain::Activity => state.play_queue = None,
            SyncDomain::Entities => {}
        }
        Ok(())
    }

    fn apply_catalog_sync(&self, server: &ServerId, page: &CatalogSyncPage) -> Fallible {
        let mut deleted_ids = Vec::new();
        {
            let mut guard = lock(&self.servers);
            let state = guard.entry(server.clone()).or_default();
            for track in &page.tracks {
                state.tracks.insert(track.id.clone(), track.clone());
            }
            for tomb in &page.tombstones {
                if tomb.kind == CatalogEntityKind::Track
                    && let Ok(id) = TrackId::new(tomb.id.clone())
                {
                    state.tracks.remove(&id);
                    deleted_ids.push(id);
                }
            }
            state
                .cursors
                .insert(SyncDomain::Catalog.as_str().to_owned(), page.next_cursor);
        }
        if !deleted_ids.is_empty() {
            self.prune_deleted_tracks(server, &deleted_ids)?;
        }
        Ok(())
    }

    fn apply_playlists_sync(&self, server: &ServerId, page: &PlaylistSyncPage) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        for summary in &page.playlists {
            let entry = state
                .playlists
                .entry(summary.id.clone())
                .or_insert_with(|| (summary.clone(), None, Vec::new()));
            entry.0 = summary.clone();
        }
        for tomb in &page.tombstones {
            state.playlists.remove(&tomb.id);
        }
        state
            .cursors
            .insert(SyncDomain::Playlists.as_str().to_owned(), page.next_cursor);
        Ok(())
    }

    fn apply_activity_sync(&self, server: &ServerId, page: &ActivitySyncPage) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        if let Some(queue) = &page.play_queue {
            state.play_queue = Some(queue.clone());
        }
        state
            .cursors
            .insert(SyncDomain::Activity.as_str().to_owned(), page.next_cursor);
        Ok(())
    }

    fn apply_entities_sync(
        &self,
        server: &ServerId,
        page: &EntitySyncPage,
        bootstrap_gen: Option<u64>,
    ) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        for entity in &page.upserts {
            let gen_val = bootstrap_gen
                .or_else(|| state.entities.get(&entity.id).map(|(g, _)| *g))
                .unwrap_or(0);
            state
                .entities
                .insert(entity.id.clone(), (gen_val, entity.clone()));
        }
        for tomb in &page.tombstones {
            state.entities.remove(&tomb.id);
        }
        for alias in &page.aliases {
            state
                .aliases
                .insert(alias.from_id.clone(), alias.to_id.clone());
        }
        state
            .cursors
            .insert(SyncDomain::Entities.as_str().to_owned(), page.next_cursor);
        Ok(())
    }

    fn finish_entities_bootstrap(&self, server: &ServerId, bootstrap_gen: u64) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        state.entities.retain(|_, (g, _)| *g == bootstrap_gen);
        Ok(())
    }

    fn federated_entity(&self, server: &ServerId, id: &str) -> Fallible<Option<FederatedEntity>> {
        let guard = lock(&self.servers);
        let Some(state) = guard.get(server) else {
            return Ok(None);
        };
        let mut cur = id;
        for _ in 0..8 {
            match state.aliases.get(cur) {
                Some(next) if next != cur => cur = next.as_str(),
                _ => break,
            }
        }
        Ok(state
            .entities
            .get(cur)
            .or_else(|| state.entities.get(id))
            .map(|(_, e)| e.clone()))
    }

    fn list_federated_entities(
        &self,
        server: &ServerId,
        kind: EntityKind,
    ) -> Fallible<Vec<FederatedEntity>> {
        let guard = lock(&self.servers);
        Ok(guard.get(server).map_or_default(|s| {
            s.entities
                .values()
                .filter(|(_, e)| e.kind == kind)
                .map(|(_, e)| e.clone())
                .collect()
        }))
    }

    fn upsert_federated_entity(&self, server: &ServerId, entity: &FederatedEntity) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        let gen_val = state.entities.get(&entity.id).map_or(0, |(g, _)| *g);
        state
            .entities
            .insert(entity.id.clone(), (gen_val, entity.clone()));
        Ok(())
    }

    fn track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<Option<Track>> {
        Ok(lock(&self.servers)
            .get(server)
            .and_then(|s| s.tracks.get(track_id).cloned()))
    }

    fn album(&self, _: &ServerId, _: &AlbumId) -> Fallible<Option<Album>> {
        Ok(None)
    }

    fn artist(&self, _: &ServerId, _: &ArtistId) -> Fallible<Option<Artist>> {
        Ok(None)
    }

    fn playlist(&self, server: &ServerId, playlist_id: &PlaylistId) -> Fallible<Option<Playlist>> {
        Ok(lock(&self.servers).get(server).and_then(|s| {
            s.playlists
                .get(playlist_id)
                .map(|(summary, _, tracks)| Playlist {
                    summary: summary.clone(),
                    track_ids: tracks.clone(),
                })
        }))
    }

    fn playlist_hydrated_updated_at_ms(
        &self,
        server: &ServerId,
        id: &PlaylistId,
    ) -> Fallible<Option<u64>> {
        Ok(lock(&self.servers)
            .get(server)
            .and_then(|s| s.playlists.get(id).and_then(|p| p.1)))
    }

    fn unhydrated_playlists(&self, server: &ServerId) -> Fallible<Vec<PlaylistId>> {
        Ok(lock(&self.servers).get(server).map_or_default(|s| {
            s.playlists
                .iter()
                .filter(|(_, (summary, hydrated, _))| {
                    hydrated.is_none_or(|ts| summary.updated_at_ms > ts)
                })
                .map(|(id, _)| id.clone())
                .collect()
        }))
    }

    fn save_hydrated_playlist(&self, server: &ServerId, playlist: &Playlist) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        state.playlists.insert(
            playlist.summary.id.clone(),
            (
                playlist.summary.clone(),
                Some(playlist.summary.updated_at_ms),
                playlist.track_ids.clone(),
            ),
        );
        Ok(())
    }

    fn prune_deleted_tracks(&self, server: &ServerId, track_ids: &[TrackId]) -> Fallible {
        let mut guard = lock(&self.servers);
        let state = guard.entry(server.clone()).or_default();
        for (_, _, tracks) in state.playlists.values_mut() {
            tracks.retain(|id| !track_ids.contains(id));
        }
        if let Some(queue) = state.play_queue.as_mut() {
            let mut new_tracks = Vec::new();
            let mut new_index = None;
            for (idx, id) in queue.track_ids.iter().enumerate() {
                if !track_ids.contains(id) {
                    if queue.current_index == Some(idx) {
                        new_index = Some(new_tracks.len());
                    }
                    new_tracks.push(id.clone());
                }
            }
            queue.track_ids = new_tracks;
            queue.current_index = new_index;
        }
        for id in track_ids {
            if let Some(bundle) = state.offline.get_mut(id) {
                bundle.stale = true;
            }
        }
        Ok(())
    }

    fn load_search_entries(&self, _: &ServerId) -> Fallible<Vec<SearchEntry>> {
        Ok(Vec::new())
    }

    fn play_queue(&self, server: &ServerId) -> Fallible<Option<PlayQueue>> {
        Ok(lock(&self.servers)
            .get(server)
            .and_then(|s| s.play_queue.clone()))
    }

    fn has_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<bool> {
        Ok(lock(&self.servers)
            .get(server)
            .is_some_and(|s| s.offline.contains_key(track_id)))
    }

    fn offline_bundle(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<OfflineBundleMeta>> {
        Ok(lock(&self.servers)
            .get(server)
            .and_then(|s| s.offline.get(track_id).cloned()))
    }

    fn mark_offline_stale(&self, server: &ServerId, track_id: &TrackId) -> Fallible {
        if let Some(bundle) = lock(&self.servers)
            .entry(server.clone())
            .or_default()
            .offline
            .get_mut(track_id)
        {
            bundle.stale = true;
        }
        Ok(())
    }

    fn read_offline_blob(&self, _: &ServerId, _: &TrackId) -> Fallible<Option<Vec<u8>>> {
        Ok(None)
    }

    fn delete_offline_track(&self, _: &ServerId, _: &TrackId) -> Fallible {
        Ok(())
    }

    fn artwork_bytes(&self, _: &ServerId, _: &ArtId, _: u32) -> Fallible<Option<Vec<u8>>> {
        Ok(None)
    }

    fn save_outbox(&self, _: &ServerId, _: &OutboxSnapshot) -> Fallible {
        Ok(())
    }

    fn load_outbox(&self, _: &ServerId) -> Fallible<OutboxSnapshot> {
        Ok(OutboxSnapshot::default())
    }
}
