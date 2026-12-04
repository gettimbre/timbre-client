//! Playlist, activity, hydration, and catalog-deletion pruning SQLite writes.

use super::{to_i64, upsert_sync_state};
use crate::codec::{decode_play_queue, encode_play_queue, encode_playlist_summary};
use crate::events::db_err;
use crate::store::SqliteStorage;
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::HashSet;
use timbre_client_kernel::{
    ActivitySyncPage, ActivityTombstoneKind, Fallible, PlayQueue, Playlist, PlaylistSyncPage,
    ServerId, SyncDomain, TrackId,
};

impl SqliteStorage {
    pub(crate) fn apply_playlists_sync_inner(
        &self,
        server: &ServerId,
        page: &PlaylistSyncPage,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting playlists sync txn", &err))?;
        for summary in &page.playlists {
            let payload = encode_playlist_summary(summary)?;
            tx.execute(
                "INSERT INTO playlists (id, name, updated_at_ms, track_count, hydrated_updated_at_ms, payload_json)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   updated_at_ms = excluded.updated_at_ms,
                   track_count = excluded.track_count,
                   payload_json = excluded.payload_json",
                params![
                    summary.id.as_str(),
                    &summary.name,
                    to_i64(summary.updated_at_ms),
                    to_i64(summary.song_count),
                    payload
                ],
            )
            .map_err(|err| db_err("upserting playlist summary", &err))?;
        }
        for tomb in &page.tombstones {
            tx.execute(
                "DELETE FROM playlists WHERE id = ?1",
                params![tomb.id.as_str()],
            )
            .map_err(|err| db_err("deleting playlist tombstone", &err))?;
        }
        upsert_sync_state(
            &tx,
            SyncDomain::Playlists,
            page.next_cursor,
            page.latest_seq,
        )?;
        tx.commit()
            .map_err(|err| db_err("committing playlists sync", &err))
    }

    pub(crate) fn apply_activity_sync_inner(
        &self,
        server: &ServerId,
        page: &ActivitySyncPage,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting activity sync txn", &err))?;
        apply_activity_upserts(&tx, page)?;
        apply_activity_tombstones(&tx, page)?;
        upsert_sync_state(&tx, SyncDomain::Activity, page.next_cursor, page.latest_seq)?;
        tx.commit()
            .map_err(|err| db_err("committing activity sync", &err))
    }

    pub(crate) fn save_hydrated_playlist_inner(
        &self,
        server: &ServerId,
        playlist: &Playlist,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting hydrated playlist txn", &err))?;
        let payload = encode_playlist_summary(&playlist.summary)?;
        let updated = to_i64(playlist.summary.updated_at_ms);
        tx.execute(
            "INSERT INTO playlists (id, name, updated_at_ms, track_count, hydrated_updated_at_ms, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?3, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               updated_at_ms = excluded.updated_at_ms,
               track_count = excluded.track_count,
               hydrated_updated_at_ms = excluded.hydrated_updated_at_ms,
               payload_json = excluded.payload_json",
            params![
                playlist.summary.id.as_str(),
                &playlist.summary.name,
                updated,
                to_i64(playlist.summary.song_count),
                payload
            ],
        )
        .map_err(|err| db_err("upserting hydrated playlist", &err))?;
        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist.summary.id.as_str()],
        )
        .map_err(|err| db_err("clearing old playlist tracks", &err))?;
        for (pos, track_id) in playlist.track_ids.iter().enumerate() {
            let pos_i64 = i64::try_from(pos).unwrap_or(i64::MAX);
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, position, track_id) VALUES (?1, ?2, ?3)",
                params![playlist.summary.id.as_str(), pos_i64, track_id.as_str()],
            )
            .map_err(|err| db_err("inserting playlist track", &err))?;
        }
        tx.commit()
            .map_err(|err| db_err("committing hydrated playlist", &err))
    }

    pub(crate) fn prune_deleted_tracks_inner(
        &self,
        server: &ServerId,
        track_ids: &[TrackId],
    ) -> Fallible {
        if track_ids.is_empty() {
            return Ok(());
        }
        let ids: Vec<&str> = track_ids.iter().map(TrackId::as_str).collect();
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting track prune txn", &err))?;
        prune_deleted_track_ids_in_tx(&tx, &ids)?;
        tx.commit()
            .map_err(|err| db_err("committing track prune", &err))
    }
}

pub(super) fn prune_deleted_track_ids_in_tx(tx: &Transaction<'_>, track_ids: &[&str]) -> Fallible {
    if track_ids.is_empty() {
        return Ok(());
    }
    let deleted_set: HashSet<&str> = track_ids.iter().copied().collect();
    let mut affected_playlists = HashSet::new();
    for &id in track_ids {
        {
            let mut stmt = tx
                .prepare("SELECT DISTINCT playlist_id FROM playlist_tracks WHERE track_id = ?1")
                .map_err(|err| db_err("finding playlists with deleted track", &err))?;
            let rows = stmt
                .query_map(params![id], |row| row.get::<_, String>(0))
                .map_err(|err| db_err("querying affected playlists", &err))?;
            for row in rows {
                affected_playlists.insert(row.map_err(|err| db_err("reading playlist id", &err))?);
            }
        }
        tx.execute(
            "DELETE FROM playlist_tracks WHERE track_id = ?1",
            params![id],
        )
        .map_err(|err| db_err("pruning playlist_tracks", &err))?;
        tx.execute("DELETE FROM download_jobs WHERE track_id = ?1", params![id])
            .map_err(|err| db_err("pruning download_jobs", &err))?;
        tx.execute(
            "UPDATE offline_tracks SET stale = 1 WHERE track_id = ?1",
            params![id],
        )
        .map_err(|err| db_err("marking deleted offline track stale", &err))?;
    }

    for pl_id in affected_playlists {
        compact_playlist_positions(tx, &pl_id)?;
    }
    prune_play_queue_tracks(tx, &deleted_set)?;
    Ok(())
}

fn apply_activity_upserts(tx: &Transaction<'_>, page: &ActivitySyncPage) -> Fallible {
    for star in &page.stars {
        tx.execute(
            "INSERT INTO favorites (kind, entity_id, starred_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(kind, entity_id) DO UPDATE SET starred_at_ms = excluded.starred_at_ms",
            params![star.kind.as_str(), &star.id, to_i64(star.starred_at_ms)],
        )
        .map_err(|err| db_err("upserting favorite", &err))?;
    }
    for rating in &page.ratings {
        tx.execute(
            "INSERT INTO ratings (kind, entity_id, rating, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(kind, entity_id) DO UPDATE SET
               rating = excluded.rating,
               updated_at_ms = excluded.updated_at_ms",
            params![
                rating.kind.as_str(),
                &rating.id,
                i64::from(rating.rating),
                to_i64(rating.updated_at_ms)
            ],
        )
        .map_err(|err| db_err("upserting rating", &err))?;
    }
    for stats in &page.track_plays {
        tx.execute(
            "INSERT INTO track_plays (track_id, play_count, last_played_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id) DO UPDATE SET
               play_count = excluded.play_count,
               last_played_ms = excluded.last_played_ms",
            params![
                stats.track_id.as_str(),
                to_i64(stats.play_count),
                stats.last_played_at_ms.map(to_i64)
            ],
        )
        .map_err(|err| db_err("upserting track_plays", &err))?;
    }
    for bm in &page.bookmarks {
        tx.execute(
            "INSERT INTO bookmarks (track_id, position_ms, comment, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(track_id) DO UPDATE SET
               position_ms = excluded.position_ms,
               comment = excluded.comment,
               updated_at_ms = excluded.updated_at_ms",
            params![
                bm.track_id.as_str(),
                to_i64(bm.position_ms),
                &bm.comment,
                to_i64(bm.updated_at_ms)
            ],
        )
        .map_err(|err| db_err("upserting bookmark", &err))?;
    }
    if let Some(queue) = &page.play_queue {
        let payload = encode_play_queue(queue)?;
        tx.execute(
            "INSERT INTO play_queue (singleton, payload_json)
             VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET payload_json = excluded.payload_json",
            params![payload],
        )
        .map_err(|err| db_err("upserting play_queue", &err))?;
    }
    Ok(())
}

fn apply_activity_tombstones(tx: &Transaction<'_>, page: &ActivitySyncPage) -> Fallible {
    for tomb in &page.tombstones {
        match tomb.kind {
            ActivityTombstoneKind::Star(k) => {
                tx.execute(
                    "DELETE FROM favorites WHERE kind = ?1 AND entity_id = ?2",
                    params![k.as_str(), &tomb.id],
                )
                .map_err(|err| db_err("deleting favorite tombstone", &err))?;
            }
            ActivityTombstoneKind::Rating(k) => {
                tx.execute(
                    "DELETE FROM ratings WHERE kind = ?1 AND entity_id = ?2",
                    params![k.as_str(), &tomb.id],
                )
                .map_err(|err| db_err("deleting rating tombstone", &err))?;
            }
            ActivityTombstoneKind::Bookmark => {
                tx.execute(
                    "DELETE FROM bookmarks WHERE track_id = ?1",
                    params![&tomb.id],
                )
                .map_err(|err| db_err("deleting bookmark tombstone", &err))?;
            }
            ActivityTombstoneKind::PlayQueue => {
                tx.execute("DELETE FROM play_queue WHERE singleton = 1", [])
                    .map_err(|err| db_err("deleting play_queue tombstone", &err))?;
            }
        }
    }
    Ok(())
}

fn compact_playlist_positions(tx: &Transaction<'_>, playlist_id: &str) -> Fallible {
    let remaining: Vec<String> = {
        let mut stmt = tx
            .prepare(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC",
            )
            .map_err(|err| db_err("reading remaining playlist tracks", &err))?;
        let rows = stmt
            .query_map(params![playlist_id], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying remaining playlist tracks", &err))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|err| db_err("reading playlist track id", &err))?);
        }
        out
    };
    tx.execute(
        "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
        params![playlist_id],
    )
    .map_err(|err| db_err("compacting playlist tracks", &err))?;
    for (idx, tr_id) in remaining.iter().enumerate() {
        tx.execute(
            "INSERT INTO playlist_tracks (playlist_id, position, track_id) VALUES (?1, ?2, ?3)",
            params![playlist_id, i64::try_from(idx).unwrap_or(i64::MAX), tr_id],
        )
        .map_err(|err| db_err("re-inserting compacted playlist track", &err))?;
    }
    Ok(())
}

fn prune_play_queue_tracks(tx: &Transaction<'_>, deleted: &HashSet<&str>) -> Fallible {
    let raw: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM play_queue WHERE singleton = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|err| db_err("reading play_queue for pruning", &err))?;
    let Some(raw_json) = raw else {
        return Ok(());
    };
    let mut queue: PlayQueue = decode_play_queue(&raw_json)?;
    let mut kept = Vec::with_capacity(queue.track_ids.len());
    let mut new_index = None;
    let mut active_removed = false;
    for (idx, tr) in queue.track_ids.into_iter().enumerate() {
        if deleted.contains(tr.as_str()) {
            if queue.current_index == Some(idx) {
                active_removed = true;
            }
        } else {
            if queue.current_index == Some(idx) {
                new_index = Some(kept.len());
            }
            kept.push(tr);
        }
    }
    if active_removed {
        queue.position_ms = 0;
        if !kept.is_empty() {
            new_index = Some(queue.current_index.unwrap_or(0).min(kept.len() - 1));
        }
    }
    queue.track_ids = kept;
    queue.current_index = new_index;
    let encoded = encode_play_queue(&queue)?;
    tx.execute(
        "UPDATE play_queue SET payload_json = ?1 WHERE singleton = 1",
        params![encoded],
    )
    .map_err(|err| db_err("updating pruned play_queue", &err))?;
    Ok(())
}
