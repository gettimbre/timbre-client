//! `CacheStore` trait implementation and read/outbox queries for [`SqliteStorage`].

use super::entities::federated_entity_in_conn;
use super::{from_i64, to_i64};
use crate::codec::catalog::{decode_album, decode_artist};
use crate::codec::outbox::{
    decode_dead_letter, decode_outbox_op, encode_dead_letter, encode_outbox_op,
};
use crate::codec::track::decode_track;
use crate::codec::{decode_play_queue, decode_playlist_summary};
use crate::events::{corrupt_err, db_err};
use crate::store::SqliteStorage;
use rusqlite::{OptionalExtension, params};
use timbre_client_kernel::{
    ActivitySyncPage, Album, AlbumId, ArtId, Artist, ArtistId, CacheStore, CatalogSyncPage,
    EntityKind, EntitySyncPage, Fallible, FederatedEntity, OfflineBundleMeta, OutboxSnapshot,
    PlayQueue, Playlist, PlaylistId, PlaylistSyncPage, SearchEntry, ServerId, SyncCursor,
    SyncDomain, Track, TrackId,
};

impl CacheStore for SqliteStorage {
    fn sync_cursor(&self, server: &ServerId, domain: SyncDomain) -> Fallible<SyncCursor> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT cursor FROM sync_state WHERE domain = ?1",
                params![domain.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading sync_state", &err))?;
        match raw {
            Some(text) => SyncCursor::parse(&text)
                .ok_or_else(|| corrupt_err(format!("invalid stored sync cursor: {text}"))),
            None => Ok(SyncCursor::START),
        }
    }

    fn reset_domain(&self, server: &ServerId, domain: SyncDomain) -> Fallible {
        self.reset_domain_inner(server, domain)
    }

    fn apply_catalog_sync(&self, server: &ServerId, page: &CatalogSyncPage) -> Fallible {
        self.apply_catalog_sync_inner(server, page)
    }

    fn apply_playlists_sync(&self, server: &ServerId, page: &PlaylistSyncPage) -> Fallible {
        self.apply_playlists_sync_inner(server, page)
    }

    fn apply_activity_sync(&self, server: &ServerId, page: &ActivitySyncPage) -> Fallible {
        self.apply_activity_sync_inner(server, page)
    }

    fn apply_entities_sync(
        &self,
        server: &ServerId,
        page: &EntitySyncPage,
        bootstrap_gen: Option<u64>,
    ) -> Fallible {
        self.apply_entities_sync_inner(server, page, bootstrap_gen)
    }

    fn finish_entities_bootstrap(&self, server: &ServerId, bootstrap_gen: u64) -> Fallible {
        self.finish_entities_bootstrap_inner(server, bootstrap_gen)
    }

    fn federated_entity(&self, server: &ServerId, id: &str) -> Fallible<Option<FederatedEntity>> {
        self.federated_entity_inner(server, id)
    }

    fn list_federated_entities(
        &self,
        server: &ServerId,
        kind: EntityKind,
    ) -> Fallible<Vec<FederatedEntity>> {
        self.list_federated_entities_inner(server, kind)
    }

    fn upsert_federated_entity(&self, server: &ServerId, entity: &FederatedEntity) -> Fallible {
        self.upsert_federated_entity_inner(server, entity)
    }

    fn track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<Option<Track>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM tracks WHERE id = ?1",
                params![track_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading track", &err))?;
        if let Some(json) = raw {
            return decode_track(&json).map(Some);
        }
        if let Some(entity) = federated_entity_in_conn(&conn, track_id.as_str())?
            && entity.kind == EntityKind::Track
        {
            return Ok(entity.to_track());
        }
        Ok(None)
    }

    fn album(&self, server: &ServerId, album_id: &AlbumId) -> Fallible<Option<Album>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM albums WHERE id = ?1",
                params![album_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading album", &err))?;
        raw.as_deref().map(decode_album).transpose()
    }

    fn artist(&self, server: &ServerId, artist_id: &ArtistId) -> Fallible<Option<Artist>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM artists WHERE id = ?1",
                params![artist_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading artist", &err))?;
        raw.as_deref().map(decode_artist).transpose()
    }

    fn playlist(&self, server: &ServerId, playlist_id: &PlaylistId) -> Fallible<Option<Playlist>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM playlists WHERE id = ?1",
                params![playlist_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading playlist", &err))?;
        let Some(summary_json) = raw else {
            return Ok(None);
        };
        let summary = decode_playlist_summary(&summary_json)?;
        let mut stmt = conn
            .prepare(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC",
            )
            .map_err(|err| db_err("preparing playlist tracks query", &err))?;
        let rows = stmt
            .query_map(params![playlist_id.as_str()], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying playlist tracks", &err))?;
        let mut track_ids = Vec::new();
        for row in rows {
            let raw_id = row.map_err(|err| db_err("reading playlist track row", &err))?;
            track_ids
                .push(TrackId::new(raw_id).map_err(|_| corrupt_err("invalid playlist track id"))?);
        }
        Ok(Some(Playlist { summary, track_ids }))
    }

    fn playlist_hydrated_updated_at_ms(
        &self,
        server: &ServerId,
        playlist_id: &PlaylistId,
    ) -> Fallible<Option<u64>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let val: Option<Option<i64>> = conn
            .query_row(
                "SELECT hydrated_updated_at_ms FROM playlists WHERE id = ?1",
                params![playlist_id.as_str()],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(|err| db_err("reading playlist hydrated timestamp", &err))?;
        Ok(val.flatten().map(from_i64))
    }

    fn unhydrated_playlists(&self, server: &ServerId) -> Fallible<Vec<PlaylistId>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT id FROM playlists
                 WHERE hydrated_updated_at_ms IS NULL
                    OR updated_at_ms > hydrated_updated_at_ms
                 ORDER BY id ASC",
            )
            .map_err(|err| db_err("preparing unhydrated playlists query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying unhydrated playlists", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading unhydrated playlist id", &err))?;
            out.push(
                PlaylistId::new(raw).map_err(|_| corrupt_err("invalid unhydrated playlist id"))?,
            );
        }
        Ok(out)
    }

    fn save_hydrated_playlist(&self, server: &ServerId, playlist: &Playlist) -> Fallible {
        self.save_hydrated_playlist_inner(server, playlist)
    }

    fn prune_deleted_tracks(&self, server: &ServerId, track_ids: &[TrackId]) -> Fallible {
        self.prune_deleted_tracks_inner(server, track_ids)
    }

    fn load_search_entries(&self, server: &ServerId) -> Fallible<Vec<SearchEntry>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT id, title, artist_name, album_title FROM tracks")
            .map_err(|err| db_err("preparing search projection query", &err))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|err| db_err("querying search projection", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let (raw_id, title, artist, album) =
                row.map_err(|err| db_err("reading search projection row", &err))?;
            let id = TrackId::new(raw_id).map_err(|_| corrupt_err("invalid search track id"))?;
            out.push(SearchEntry::new(id, title, artist, album));
        }
        Ok(out)
    }

    fn play_queue(&self, server: &ServerId) -> Fallible<Option<PlayQueue>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM play_queue WHERE singleton = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading play_queue", &err))?;
        raw.as_deref().map(decode_play_queue).transpose()
    }

    fn has_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<bool> {
        self.has_offline_track_inner(server, track_id)
    }

    fn offline_bundle(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<OfflineBundleMeta>> {
        self.offline_bundle_inner(server, track_id)
    }

    fn mark_offline_stale(&self, server: &ServerId, track_id: &TrackId) -> Fallible {
        self.mark_offline_stale_inner(server, track_id)
    }

    fn read_offline_blob(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<Vec<u8>>> {
        self.read_offline_blob_inner(server, track_id)
    }

    fn delete_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible {
        self.delete_offline_track_inner(server, track_id)
    }

    fn artwork_bytes(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<Vec<u8>>> {
        self.read_cached_artwork_bytes(server, art_id, size_px)
    }

    fn save_outbox(&self, server: &ServerId, snapshot: &OutboxSnapshot) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting outbox save txn", &err))?;
        tx.execute(
            "INSERT INTO outbox_meta (singleton, next_seq)
             VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET next_seq = excluded.next_seq",
            params![to_i64(snapshot.next_seq)],
        )
        .map_err(|err| db_err("upserting outbox_meta", &err))?;
        tx.execute_batch("DELETE FROM outbox_pending; DELETE FROM outbox_dead_letter;")
            .map_err(|err| db_err("clearing outbox rows", &err))?;
        for op in &snapshot.pending {
            let payload = encode_outbox_op(op)?;
            tx.execute(
                "INSERT INTO outbox_pending (seq, payload_json)
                 VALUES (?1, ?2)
                 ON CONFLICT(seq) DO UPDATE SET payload_json = excluded.payload_json",
                params![to_i64(op.seq), payload],
            )
            .map_err(|err| db_err("inserting outbox_pending", &err))?;
        }
        for entry in &snapshot.dead_letter {
            let payload = encode_dead_letter(entry)?;
            tx.execute(
                "INSERT INTO outbox_dead_letter (seq, payload_json)
                 VALUES (?1, ?2)
                 ON CONFLICT(seq) DO UPDATE SET payload_json = excluded.payload_json",
                params![to_i64(entry.op.seq), payload],
            )
            .map_err(|err| db_err("inserting outbox_dead_letter", &err))?;
        }
        tx.commit()
            .map_err(|err| db_err("committing outbox snapshot", &err))?;
        Ok(())
    }

    fn load_outbox(&self, server: &ServerId) -> Fallible<OutboxSnapshot> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let next_seq = conn
            .query_row(
                "SELECT next_seq FROM outbox_meta WHERE singleton = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|err| db_err("reading outbox_meta", &err))?
            .map_or(1, from_i64);

        let mut pending = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT payload_json FROM outbox_pending ORDER BY seq ASC")
                .map_err(|err| db_err("preparing outbox_pending query", &err))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|err| db_err("querying outbox_pending", &err))?;
            for row in rows {
                let raw = row.map_err(|err| db_err("reading outbox_pending row", &err))?;
                // Skip individual malformed rows rather than failing the whole queue load.
                if let Ok(op) = decode_outbox_op(&raw) {
                    pending.push(op);
                }
            }
        }

        let mut dead_letter = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT payload_json FROM outbox_dead_letter ORDER BY seq ASC")
                .map_err(|err| db_err("preparing outbox_dead_letter query", &err))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|err| db_err("querying outbox_dead_letter", &err))?;
            for row in rows {
                let raw = row.map_err(|err| db_err("reading outbox_dead_letter row", &err))?;
                if let Ok(entry) = decode_dead_letter(&raw) {
                    dead_letter.push(entry);
                }
            }
        }

        Ok(OutboxSnapshot {
            next_seq,
            pending,
            dead_letter,
        })
    }

    fn lyrics_offset_ms(&self, server: &ServerId, track_id: &TrackId) -> Fallible<i32> {
        self.lyrics_offset_ms_inner(server, track_id)
    }

    fn set_lyrics_offset_ms(
        &self,
        server: &ServerId,
        track_id: &TrackId,
        offset_ms: i32,
        updated_at_ms: u64,
    ) -> Fallible {
        self.set_lyrics_offset_ms_inner(server, track_id, offset_ms, updated_at_ms)
    }
}
