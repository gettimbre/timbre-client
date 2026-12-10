//! Local mirror favorites, ratings, play queue, and offline bundle inventory queries.

use crate::codec::catalog::decode_album;
use crate::codec::encode_play_queue;
use crate::codec::track::decode_track;
use crate::events::{corrupt_err, db_err};
use crate::store::SqliteStorage;
use crate::sync_io::entities::federated_entity_in_conn;
use crate::sync_io::to_i64;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use timbre_client_kernel::{
    Album, AlbumSort, EntityKind, Fallible, FavoriteKind, PlayQueue, ServerId, Track, TrackId,
    unavailable_track_stub,
};

impl SqliteStorage {
    /// Return all starred `(FavoriteKind, entity_id)` pairs in the local mirror.
    ///
    /// # Errors
    /// Returns a storage error if SQLite cannot be queried.
    pub fn list_favorite_ids(&self, server: &ServerId) -> Fallible<Vec<(FavoriteKind, String)>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT kind, entity_id FROM favorites ORDER BY starred_at_ms DESC")
            .map_err(|err| db_err("preparing list_favorite_ids query", &err))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|err| db_err("querying favorites", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let (kind_raw, entity_id) = row.map_err(|err| db_err("reading favorite row", &err))?;
            if let Some(kind) = FavoriteKind::parse(&kind_raw) {
                out.push((kind, entity_id));
            }
        }
        Ok(out)
    }

    /// Return mirrored starred albums and starred tracks.
    ///
    /// # Errors
    /// Returns a storage error if SQLite or record decoding fails.
    pub fn list_favorites(&self, server: &ServerId) -> Fallible<(Vec<Album>, Vec<Track>)> {
        let albums = self.list_albums(server, AlbumSort::Starred)?;
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT entity_id FROM favorites
                 WHERE kind = 'track'
                 ORDER BY starred_at_ms DESC",
            )
            .map_err(|err| db_err("preparing starred tracks query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying starred tracks", &err))?;
        let mut entity_ids = Vec::new();
        for row in rows {
            entity_ids.push(row.map_err(|err| db_err("reading starred track row", &err))?);
        }
        let mut tracks = Vec::with_capacity(entity_ids.len());
        for entity_id in entity_ids {
            let local_raw: Option<String> = conn
                .query_row(
                    "SELECT payload_json FROM tracks WHERE id = ?1",
                    params![&entity_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|err| db_err("reading starred local track", &err))?;
            if let Some(raw) = local_raw {
                tracks.push(decode_track(&raw)?);
                continue;
            }
            if let Some(entity) = federated_entity_in_conn(&conn, &entity_id)?
                && entity.kind == EntityKind::Track
                && let Some(track) = entity.to_track()
            {
                tracks.push(track);
                continue;
            }
            if let Ok(track_id) = TrackId::new(entity_id)
                && track_id.is_remote()
            {
                tracks.push(unavailable_track_stub(&track_id));
            }
        }
        Ok((albums, tracks))
    }

    /// Apply an optimistic local favorite mutation to `favorites`.
    ///
    /// # Errors
    /// Returns a storage error if the write fails.
    pub fn set_local_favorite(
        &self,
        server: &ServerId,
        kind: FavoriteKind,
        entity_id: &str,
        starred: bool,
        now_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        if starred {
            conn.execute(
                "INSERT INTO favorites (kind, entity_id, starred_at_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(kind, entity_id) DO UPDATE SET starred_at_ms = excluded.starred_at_ms",
                params![kind.as_str(), entity_id, to_i64(now_ms)],
            )
            .map_err(|err| db_err("upserting local favorite", &err))?;
        } else {
            conn.execute(
                "DELETE FROM favorites WHERE kind = ?1 AND entity_id = ?2",
                params![kind.as_str(), entity_id],
            )
            .map_err(|err| db_err("deleting local favorite", &err))?;
        }
        Ok(())
    }

    /// Apply an optimistic local rating mutation to `ratings`.
    ///
    /// # Errors
    /// Returns a storage error if the write fails.
    pub fn set_local_rating(
        &self,
        server: &ServerId,
        kind: FavoriteKind,
        entity_id: &str,
        rating: Option<u8>,
        now_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        if let Some(stars) = rating {
            conn.execute(
                "INSERT INTO ratings (kind, entity_id, rating, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(kind, entity_id) DO UPDATE SET
                   rating = excluded.rating,
                   updated_at_ms = excluded.updated_at_ms",
                params![
                    kind.as_str(),
                    entity_id,
                    i64::from(stars.clamp(1, 5)),
                    to_i64(now_ms)
                ],
            )
            .map_err(|err| db_err("upserting local rating", &err))?;
        } else {
            conn.execute(
                "DELETE FROM ratings WHERE kind = ?1 AND entity_id = ?2",
                params![kind.as_str(), entity_id],
            )
            .map_err(|err| db_err("deleting local rating", &err))?;
        }
        Ok(())
    }

    /// Load all mirrored user ratings as a `(FavoriteKind, entity_id) -> 1..=5` map.
    ///
    /// # Errors
    /// Returns a storage error if SQLite cannot be queried.
    pub fn ratings_map(&self, server: &ServerId) -> Fallible<HashMap<(FavoriteKind, String), u8>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT kind, entity_id, rating FROM ratings")
            .map_err(|err| db_err("preparing ratings_map query", &err))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|err| db_err("querying ratings", &err))?;
        let mut out = HashMap::new();
        for row in rows {
            let (kind_raw, entity_id, val) =
                row.map_err(|err| db_err("reading rating row", &err))?;
            if let Some(kind) = FavoriteKind::parse(&kind_raw)
                && let Ok(stars) = u8::try_from(val)
            {
                out.insert((kind, entity_id), stars.clamp(1, 5));
            }
        }
        Ok(out)
    }

    /// Save the play queue snapshot locally using `ON CONFLICT DO UPDATE`.
    ///
    /// # Errors
    /// Returns a storage error if encoding or SQLite write fails.
    pub fn save_local_play_queue(&self, server: &ServerId, queue: &PlayQueue) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let payload = encode_play_queue(queue)?;
        conn.execute(
            "INSERT INTO play_queue (singleton, payload_json)
             VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET payload_json = excluded.payload_json",
            params![payload],
        )
        .map_err(|err| db_err("saving local play_queue", &err))?;
        Ok(())
    }

    /// List all committed offline track ids for `server`.
    ///
    /// # Errors
    /// Returns a storage error if SQLite cannot be queried.
    pub fn offline_track_ids(&self, server: &ServerId) -> Fallible<Vec<TrackId>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT track_id FROM offline_tracks ORDER BY committed_at_ms DESC")
            .map_err(|err| db_err("preparing offline_track_ids query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying offline_tracks", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading offline track row", &err))?;
            out.push(TrackId::new(raw).map_err(|_| corrupt_err("invalid offline track id"))?);
        }
        Ok(out)
    }

    /// Count committed offline tracks for `server`.
    ///
    /// # Errors
    /// Returns a storage error if SQLite cannot be queried.
    pub fn offline_track_count(&self, server: &ServerId) -> Fallible<usize> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM offline_tracks", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|err| db_err("counting offline_tracks", &err))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Return up to `limit` most recently played albums ordered by latest `last_played_ms`.
    ///
    /// # Errors
    /// Returns a storage error if SQLite or album decoding fails.
    pub fn recent_albums(&self, server: &ServerId, limit: usize) -> Fallible<Vec<Album>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn
            .prepare(
                "SELECT a.payload_json
                 FROM albums a
                 INNER JOIN (
                     SELECT t.album_id, MAX(tp.last_played_ms) AS recent_ms
                     FROM track_plays tp
                     INNER JOIN tracks t ON t.id = tp.track_id
                     WHERE tp.last_played_ms IS NOT NULL
                     GROUP BY t.album_id
                 ) r ON r.album_id = a.id
                 ORDER BY r.recent_ms DESC
                 LIMIT ?1",
            )
            .map_err(|err| db_err("preparing recent_albums query", &err))?;
        let rows = stmt
            .query_map(params![lim], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying recent_albums", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading recent album row", &err))?;
            out.push(decode_album(&raw)?);
        }
        Ok(out)
    }
}
