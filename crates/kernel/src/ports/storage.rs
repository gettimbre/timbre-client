//! Per-server local mirror, offline bundle, artwork cache, and outbox storage port.

use crate::failure::Fallible;
use crate::ids::{AlbumId, ArtId, ArtistId, PlaylistId, ServerId, TrackId};
use crate::model::{Album, Artist, PlayQueue, Playlist, Track};
use crate::model_federation::{EntityKind, EntitySyncPage, FederatedEntity};
use crate::model_sync::{
    ActivitySyncPage, CatalogSyncPage, OfflineBundleMeta, OutboxSnapshot, PlaylistSyncPage,
    SyncDomain,
};
use crate::search::SearchEntry;
use crate::sync::SyncCursor;

/// Per-server local mirror, offline bundle, artwork cache, and outbox storage port.
pub trait CacheStore: Send + Sync {
    /// Read the persisted sync cursor for `(server, domain)`, defaulting to [`SyncCursor::START`].
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be queried.
    fn sync_cursor(&self, server: &ServerId, domain: SyncDomain) -> Fallible<SyncCursor>;

    /// Clear ONLY `domain`'s mirrored rows for `server` and reset its sync cursor to [`SyncCursor::START`].
    ///
    /// # Errors
    /// Returns a storage failure if the reset transaction fails.
    fn reset_domain(&self, server: &ServerId, domain: SyncDomain) -> Fallible;

    /// Apply one catalog sync page transactionally (`ON CONFLICT DO UPDATE`), advancing `sync_state`.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn apply_catalog_sync(&self, server: &ServerId, page: &CatalogSyncPage) -> Fallible;

    /// Apply one playlist sync page transactionally (`ON CONFLICT DO UPDATE`), advancing `sync_state`.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn apply_playlists_sync(&self, server: &ServerId, page: &PlaylistSyncPage) -> Fallible;

    /// Apply one activity sync page transactionally (`ON CONFLICT DO UPDATE`), advancing `sync_state`.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn apply_activity_sync(&self, server: &ServerId, page: &ActivitySyncPage) -> Fallible;

    /// Apply one federated entities sync page transactionally, tagging rows with
    /// `bootstrap_gen` during bootstrap so stale rows can be swept on completion.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn apply_entities_sync(
        &self,
        server: &ServerId,
        page: &EntitySyncPage,
        bootstrap_gen: Option<u64>,
    ) -> Fallible {
        let _ = (server, page, bootstrap_gen);
        Ok(())
    }

    /// Delete federated entity rows not tagged with `bootstrap_gen` once a full
    /// `entities` bootstrap completes (`has_more == false`).
    ///
    /// # Errors
    /// Returns a storage failure if the sweep transaction fails.
    fn finish_entities_bootstrap(&self, server: &ServerId, bootstrap_gen: u64) -> Fallible {
        let _ = (server, bootstrap_gen);
        Ok(())
    }

    /// Look up a cached federated entity by canonical or aliased id.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn federated_entity(&self, server: &ServerId, id: &str) -> Fallible<Option<FederatedEntity>> {
        let _ = (server, id);
        Ok(None)
    }

    /// List all cached federated entities of `kind` for `server`.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be queried.
    fn list_federated_entities(
        &self,
        server: &ServerId,
        kind: EntityKind,
    ) -> Fallible<Vec<FederatedEntity>> {
        let _ = (server, kind);
        Ok(Vec::new())
    }

    /// Optimistically store or refresh one federated entity snapshot locally
    /// (for example when starring or adding a search result to a playlist).
    ///
    /// # Errors
    /// Returns a storage failure if the write fails.
    fn upsert_federated_entity(&self, server: &ServerId, entity: &FederatedEntity) -> Fallible {
        let _ = (server, entity);
        Ok(())
    }

    /// Look up a hydrated catalog track from the local mirror.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<Option<Track>>;

    /// Look up a hydrated catalog album from the local mirror.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn album(&self, server: &ServerId, album_id: &AlbumId) -> Fallible<Option<Album>>;

    /// Look up a hydrated catalog artist from the local mirror.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn artist(&self, server: &ServerId, artist_id: &ArtistId) -> Fallible<Option<Artist>>;

    /// Look up a hydrated playlist (summary + ordered track ids) from the local mirror.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn playlist(&self, server: &ServerId, playlist_id: &PlaylistId) -> Fallible<Option<Playlist>>;

    /// Return the `hydrated_updated_at_ms` timestamp for `playlist_id`, or `None` if unhydrated.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn playlist_hydrated_updated_at_ms(
        &self,
        server: &ServerId,
        playlist_id: &PlaylistId,
    ) -> Fallible<Option<u64>>;

    /// Return playlist ids whose hydrated tracks are missing or older than `updated_at_ms`.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be queried.
    fn unhydrated_playlists(&self, server: &ServerId) -> Fallible<Vec<PlaylistId>>;

    /// Persist a fully hydrated playlist (summary + ordered track ids) and record `hydrated_updated_at_ms`.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn save_hydrated_playlist(&self, server: &ServerId, playlist: &Playlist) -> Fallible;

    /// Prune deleted catalog `track_ids` from local playlists and `play_queue`, and flag stale offline state.
    ///
    /// # Errors
    /// Returns a storage failure if the pruning transaction fails.
    fn prune_deleted_tracks(&self, server: &ServerId, track_ids: &[TrackId]) -> Fallible;

    /// Load compact search entries without decoding full track JSON payloads.
    ///
    /// # Errors
    /// Returns a storage failure if the query fails.
    fn load_search_entries(&self, server: &ServerId) -> Fallible<Vec<SearchEntry>>;

    /// Load the locally mirrored cross-device play queue, if present.
    ///
    /// # Errors
    /// Returns a storage failure if the query fails.
    fn play_queue(&self, server: &ServerId) -> Fallible<Option<PlayQueue>>;

    /// Return whether an atomic offline audio bundle exists for `track_id`.
    ///
    /// # Errors
    /// Returns a storage failure if the cache index cannot be queried.
    fn has_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<bool>;

    /// Look up committed offline bundle metadata for `track_id`, if present.
    ///
    /// # Errors
    /// Returns a storage failure if the query fails.
    fn offline_bundle(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<OfflineBundleMeta>>;

    /// Mark an existing offline bundle for `track_id` as stale.
    ///
    /// # Errors
    /// Returns a storage failure if the update fails.
    fn mark_offline_stale(&self, server: &ServerId, track_id: &TrackId) -> Fallible;

    /// Read committed offline audio blob bytes for `track_id`, if present.
    ///
    /// # Errors
    /// Returns a storage failure if disk read fails.
    fn read_offline_blob(&self, server: &ServerId, track_id: &TrackId)
    -> Fallible<Option<Vec<u8>>>;

    /// Delete a committed offline bundle and remove its blob file if unreferenced.
    ///
    /// # Errors
    /// Returns a storage failure if removal fails.
    fn delete_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible;

    /// Look up cached artwork bytes by `art_id` and requested pixel size.
    ///
    /// # Errors
    /// Returns a storage failure if disk access fails.
    fn artwork_bytes(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<Vec<u8>>>;

    /// Persist the offline mutation outbox snapshot atomically.
    ///
    /// # Errors
    /// Returns a storage failure if the write transaction fails.
    fn save_outbox(&self, server: &ServerId, snapshot: &OutboxSnapshot) -> Fallible;

    /// Restore the persisted offline mutation outbox snapshot.
    ///
    /// # Errors
    /// Returns a storage failure if the query fails.
    fn load_outbox(&self, server: &ServerId) -> Fallible<OutboxSnapshot>;

    /// Read the persisted lyrics timing offset (in milliseconds) for `track_id`, defaulting to `0`.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be queried.
    fn lyrics_offset_ms(&self, server: &ServerId, track_id: &TrackId) -> Fallible<i32> {
        let _ = (server, track_id);
        Ok(0)
    }

    /// Persist or clear (`offset_ms == 0`) the lyrics timing offset for `track_id`.
    ///
    /// # Errors
    /// Returns a storage failure if the write fails.
    fn set_lyrics_offset_ms(
        &self,
        server: &ServerId,
        track_id: &TrackId,
        offset_ms: i32,
        updated_at_ms: u64,
    ) -> Fallible {
        let _ = (server, track_id, offset_ms, updated_at_ms);
        Ok(())
    }
}
