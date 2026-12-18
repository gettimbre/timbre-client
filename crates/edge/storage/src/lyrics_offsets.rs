//! Per-track synced lyrics timing offset persistence in `catalog.db`.

use crate::events::db_err;
use crate::store::SqliteStorage;
use rusqlite::{OptionalExtension, params};
use timbre_client_kernel::{Fallible, ServerId, TrackId};

const LYRICS_OFFSET_MIN_MS: i32 = -15_000;
const LYRICS_OFFSET_MAX_MS: i32 = 15_000;

fn clamp_offset(offset_ms: i32) -> i32 {
    offset_ms.clamp(LYRICS_OFFSET_MIN_MS, LYRICS_OFFSET_MAX_MS)
}

impl SqliteStorage {
    pub(crate) fn lyrics_offset_ms_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<i32> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let stored: Option<i64> = conn
            .query_row(
                "SELECT offset_ms FROM lyrics_offsets WHERE track_id = ?1",
                params![track_id.as_str()],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|err| db_err("reading lyrics_offsets", &err))?;
        let raw = stored
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or_else(|| {
                stored.map_or(0, |v| {
                    if v < 0 {
                        LYRICS_OFFSET_MIN_MS
                    } else {
                        LYRICS_OFFSET_MAX_MS
                    }
                })
            });
        Ok(clamp_offset(raw))
    }

    pub(crate) fn set_lyrics_offset_ms_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
        offset_ms: i32,
        updated_at_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let clamped = clamp_offset(offset_ms);
        if clamped == 0 {
            conn.execute(
                "DELETE FROM lyrics_offsets WHERE track_id = ?1",
                params![track_id.as_str()],
            )
            .map_err(|err| db_err("deleting lyrics_offsets row", &err))?;
            return Ok(());
        }
        let ts = i64::try_from(updated_at_ms).unwrap_or(i64::MAX);
        conn.execute(
            "INSERT INTO lyrics_offsets (track_id, offset_ms, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id) DO UPDATE SET
               offset_ms = excluded.offset_ms,
               updated_at_ms = excluded.updated_at_ms",
            params![track_id.as_str(), i64::from(clamped), ts],
        )
        .map_err(|err| db_err("writing lyrics_offsets row", &err))?;
        Ok(())
    }
}
