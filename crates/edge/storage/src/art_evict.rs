//! Disk artwork cache orphan unlinking and bounded LRU byte eviction.

use crate::events::db_err;
use crate::offline::validate_single_filename;
use crate::sync_io::to_i64;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::path::Path;
use timbre_client_kernel::Fallible;

/// Default maximum disk budget for cached cover artwork per server profile (`256 MiB`).
pub const DEFAULT_MAX_ART_CACHE_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) fn touch_art_timestamp(conn: &Connection, art_id: &str, size_px: u32, now_ms: u64) {
    let _ = conn.execute(
        "UPDATE art_cache SET fetched_at_ms = ?1 WHERE art_id = ?2 AND size_px = ?3 AND not_found = 0",
        params![to_i64(now_ms), art_id, i64::from(size_px)],
    );
}

pub(crate) fn existing_art_file(
    conn: &Connection,
    art_id: &str,
    size_px: u32,
) -> Fallible<Option<String>> {
    conn.query_row(
        "SELECT file_name FROM art_cache WHERE art_id = ?1 AND size_px = ?2 AND not_found = 0",
        params![art_id, i64::from(size_px)],
        |r| r.get::<_, Option<String>>(0),
    )
    .optional()
    .map(Option::flatten)
    .map_err(|err| db_err("reading previous art_cache file_name", &err))
}

pub(crate) fn unlink_if_unreferenced(
    conn: &Connection,
    art_dir: &Path,
    file_name: &str,
) -> Fallible {
    let refs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM art_cache WHERE file_name = ?1",
            params![file_name],
            |r| r.get(0),
        )
        .map_err(|err| db_err("counting art_cache file references", &err))?;
    if refs == 0 {
        let safe = validate_single_filename(file_name)?;
        let _ = std::fs::remove_file(art_dir.join(safe));
    }
    Ok(())
}

pub(crate) fn evict_lru_to_cap(conn: &mut Connection, art_dir: &Path, max_bytes: u64) -> Fallible {
    let total: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(bytes), 0) FROM art_cache WHERE not_found = 0",
            [],
            |r| r.get(0),
        )
        .map_err(|err| db_err("summing art_cache bytes", &err))?;
    let mut current = u64::try_from(total).unwrap_or(0);
    if current <= max_bytes {
        return Ok(());
    }

    let mut stmt = conn
        .prepare(
            "SELECT art_id, size_px, file_name, bytes
             FROM art_cache
             WHERE not_found = 0
               AND art_id NOT IN (
                   SELECT artwork_id FROM offline_tracks WHERE artwork_id IS NOT NULL
               )
             ORDER BY fetched_at_ms ASC, art_id ASC, size_px ASC",
        )
        .map_err(|err| db_err("preparing art_cache LRU scan", &err))?;
    let candidates: Vec<(String, i64, Option<String>, u64)> = stmt
        .query_map([], |r| {
            let bytes_raw = r.get::<_, i64>(3)?;
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                u64::try_from(bytes_raw).unwrap_or(0),
            ))
        })
        .map_err(|err| db_err("querying art_cache LRU rows", &err))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| db_err("reading art_cache LRU row", &err))?;
    drop(stmt);

    let mut to_delete = Vec::new();
    let mut candidate_files = HashSet::new();
    for (art_id, size_px, file_name, bytes) in candidates {
        if current <= max_bytes {
            break;
        }
        current = current.saturating_sub(bytes);
        to_delete.push((art_id, size_px));
        if let Some(name) = file_name {
            candidate_files.insert(name);
        }
    }
    if to_delete.is_empty() {
        return Ok(());
    }

    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting art_cache eviction txn", &err))?;
    for (art_id, size_px) in &to_delete {
        tx.execute(
            "DELETE FROM art_cache WHERE art_id = ?1 AND size_px = ?2",
            params![art_id, size_px],
        )
        .map_err(|err| db_err("evicting art_cache row", &err))?;
    }
    tx.commit()
        .map_err(|err| db_err("committing art_cache eviction", &err))?;

    for file_name in candidate_files {
        unlink_if_unreferenced(conn, art_dir, &file_name)?;
    }
    Ok(())
}
