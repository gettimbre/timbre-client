//! Content-addressed disk artwork cache with conditional `ETag` support and
//! bounded TTL negative caching strictly for HTTP `404` responses.

use crate::art_evict::{
    DEFAULT_MAX_ART_CACHE_BYTES, evict_lru_to_cap, existing_art_file, touch_art_timestamp,
    unlink_if_unreferenced,
};
use crate::codec::sha256_hex;
use crate::events::{db_err, io_err};
use crate::offline::{TempFileGuard, validate_single_filename};
use crate::store::SqliteStorage;
use crate::sync_io::{from_i64, to_i64};
use rusqlite::{OptionalExtension, params};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{ArtId, Fallible, ServerId};

/// Default TTL for negative-cached HTTP `404` artwork misses (`300s`).
pub const DEFAULT_NEGATIVE_ART_TTL_MS: u64 = 300_000;

static ART_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Result of querying the local disk artwork cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtCacheLookup {
    /// Positive hit carrying encoded image bytes and validators.
    Hit {
        /// Encoded image payload.
        data: Vec<u8>,
        /// Stored MIME type.
        content_type: String,
        /// Stored `ETag`, if present.
        etag: Option<String>,
    },
    /// Active negative cache hit from a recent HTTP `404` (within TTL).
    NegativeNotFound,
    /// Cache miss (or expired negative entry), optionally carrying a cached `ETag`.
    Miss {
        /// Prior `ETag` suitable for `If-None-Match` revalidation.
        etag: Option<String>,
    },
}

impl SqliteStorage {
    /// Persist positive cover artwork bytes atomically under `art/<sha256>.bin`
    /// and upsert `art_cache` (`not_found = 0`).
    ///
    /// # Errors
    /// Returns an I/O or SQLite storage failure on write errors.
    #[expect(
        clippy::too_many_arguments,
        reason = "artwork cache entry records server, art id, size, bytes, mime, etag, and timestamp"
    )]
    pub fn put_artwork(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        data: &[u8],
        content_type: &str,
        etag: Option<&str>,
        now_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let sha256 = sha256_hex(data);
        let file_name = format!("{sha256}.bin");
        let final_path = profile.art_dir.join(&file_name);
        if !final_path.exists() {
            let seq = ART_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp_path = profile
                .art_dir
                .join(format!("{sha256}.{}.{seq}.tmp", std::process::id()));
            let mut guard = TempFileGuard::new(tmp_path.clone());
            let mut file = std::fs::File::create(&tmp_path)
                .map_err(|err| io_err("creating artwork temp file", &err))?;
            file.write_all(data)
                .map_err(|err| io_err("writing artwork temp file", &err))?;
            file.sync_data()
                .map_err(|err| io_err("flushing artwork temp file", &err))?;
            drop(file);
            if !final_path.exists() {
                std::fs::rename(&tmp_path, &final_path)
                    .map_err(|err| io_err("renaming artwork file", &err))?;
                guard.disarm();
            }
        }

        let mut conn = profile.lock_conn();
        let prev_file = existing_art_file(&conn, art_id.as_str(), size_px)?;
        let bytes = i64::try_from(data.len()).unwrap_or(i64::MAX);
        conn.execute(
            "INSERT INTO art_cache (art_id, size_px, etag, content_type, file_name, bytes, fetched_at_ms, not_found)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
             ON CONFLICT(art_id, size_px) DO UPDATE SET
               etag = excluded.etag,
               content_type = excluded.content_type,
               file_name = excluded.file_name,
               bytes = excluded.bytes,
               fetched_at_ms = excluded.fetched_at_ms,
               not_found = 0",
            params![
                art_id.as_str(),
                i64::from(size_px),
                etag,
                content_type,
                &file_name,
                bytes,
                to_i64(now_ms),
            ],
        )
        .map_err(|err| db_err("upserting art_cache hit", &err))?;
        if let Some(old) = prev_file
            && old != file_name
        {
            unlink_if_unreferenced(&conn, &profile.art_dir, &old)?;
        }
        evict_lru_to_cap(&mut conn, &profile.art_dir, DEFAULT_MAX_ART_CACHE_BYTES)?;
        Ok(())
    }

    /// Negative-cache an explicit HTTP `404 Not Found` artwork lookup.
    ///
    /// Callers MUST call this ONLY for HTTP `404` -- NEVER for `5xx`, `503`, or timeouts.
    ///
    /// # Errors
    /// Returns a SQLite storage failure on write errors.
    pub fn put_artwork_not_found(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        now_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let prev_file = existing_art_file(&conn, art_id.as_str(), size_px)?;
        conn.execute(
            "INSERT INTO art_cache (art_id, size_px, etag, content_type, file_name, bytes, fetched_at_ms, not_found)
             VALUES (?1, ?2, NULL, NULL, NULL, 0, ?3, 1)
             ON CONFLICT(art_id, size_px) DO UPDATE SET
               etag = NULL,
               content_type = NULL,
               file_name = NULL,
               bytes = 0,
               fetched_at_ms = excluded.fetched_at_ms,
               not_found = 1",
            params![art_id.as_str(), i64::from(size_px), to_i64(now_ms)],
        )
        .map_err(|err| db_err("upserting art_cache 404 negative entry", &err))?;
        if let Some(old) = prev_file {
            unlink_if_unreferenced(&conn, &profile.art_dir, &old)?;
        }
        Ok(())
    }

    /// Record a failed HTTP artwork attempt cleanly: caches negative miss ONLY on
    /// HTTP `404` and ignores `5xx`/`503`/timeout statuses so transient server
    /// pressure never poisons the cache.
    ///
    /// # Errors
    /// Returns a storage error if persisting a `404` entry fails.
    pub fn record_artwork_http_error(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        http_status: Option<u16>,
        now_ms: u64,
    ) -> Fallible {
        if http_status == Some(404) {
            self.put_artwork_not_found(server, art_id, size_px, now_ms)?;
        }
        Ok(())
    }

    /// Look up cached artwork bytes, active `404` negative cache, or conditional `ETag`.
    ///
    /// # Errors
    /// Returns an I/O or SQLite error on storage failure.
    pub fn lookup_artwork(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        now_ms: u64,
    ) -> Fallible<ArtCacheLookup> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let row = conn
            .query_row(
                "SELECT etag, content_type, file_name, fetched_at_ms, not_found
                 FROM art_cache WHERE art_id = ?1 AND size_px = ?2",
                params![art_id.as_str(), i64::from(size_px)],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(|err| db_err("reading art_cache", &err))?;

        let Some((etag, content_type, file_name, fetched_at, not_found)) = row else {
            return Ok(ArtCacheLookup::Miss { etag: None });
        };
        let fetched_ms = from_i64(fetched_at);
        if not_found != 0 {
            if now_ms.saturating_sub(fetched_ms) < self.negative_art_ttl_ms() {
                return Ok(ArtCacheLookup::NegativeNotFound);
            }
            return Ok(ArtCacheLookup::Miss { etag: None });
        }

        let Some(name) = file_name else {
            return Ok(ArtCacheLookup::Miss { etag: None });
        };
        let safe_name = validate_single_filename(&name)?;
        let path = profile.art_dir.join(safe_name);
        match std::fs::read(&path) {
            Ok(data) => {
                if now_ms > fetched_ms {
                    touch_art_timestamp(&conn, art_id.as_str(), size_px, now_ms);
                }
                Ok(ArtCacheLookup::Hit {
                    data,
                    content_type: content_type
                        .unwrap_or_else(|| "application/octet-stream".to_owned()),
                    etag,
                })
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(ArtCacheLookup::Miss { etag: None })
            }
            Err(err) => Err(io_err("reading cached artwork file", &err)),
        }
    }

    /// Look up cached artwork at exact `size_px`, falling back to the largest
    /// positively cached variant for `art_id` when the exact size is absent.
    ///
    /// Used in offline mode so downloaded cover art (for example `512px`) still
    /// renders in smaller slots (`96px`, `256px`) without network access.
    ///
    /// # Errors
    /// Returns an I/O or SQLite error on storage failure.
    pub fn lookup_artwork_or_largest(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        now_ms: u64,
    ) -> Fallible<ArtCacheLookup> {
        let exact = self.lookup_artwork(server, art_id, size_px, now_ms)?;
        if matches!(exact, ArtCacheLookup::Hit { .. }) {
            return Ok(exact);
        }

        let profile = self.profile(server)?;
        let candidates: Vec<(Option<String>, Option<String>, String)> = {
            let conn = profile.lock_conn();
            let mut stmt = conn
                .prepare(
                    "SELECT etag, content_type, file_name
                     FROM art_cache
                     WHERE art_id = ?1 AND not_found = 0 AND file_name IS NOT NULL
                     ORDER BY size_px DESC",
                )
                .map_err(|err| db_err("preparing fallback art_cache query", &err))?;
            let rows = stmt
                .query_map(params![art_id.as_str()], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(|err| db_err("querying fallback art_cache rows", &err))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|err| db_err("reading fallback art_cache row", &err))?
        };

        for (etag, content_type, name) in candidates {
            let safe_name = validate_single_filename(&name)?;
            let path = profile.art_dir.join(safe_name);
            match std::fs::read(&path) {
                Ok(data) => {
                    return Ok(ArtCacheLookup::Hit {
                        data,
                        content_type: content_type
                            .unwrap_or_else(|| "application/octet-stream".to_owned()),
                        etag,
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(io_err("reading fallback cached artwork file", &err)),
            }
        }
        Ok(exact)
    }

    /// Clear all negative-cached HTTP `404` artwork entries for `server` so newly
    /// scanned cover art can be fetched immediately without waiting for TTL expiry.
    ///
    /// # Errors
    /// Returns a SQLite storage failure on delete error.
    pub fn clear_negative_artwork(&self, server: &ServerId) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute("DELETE FROM art_cache WHERE not_found = 1", [])
            .map_err(|err| db_err("clearing negative art_cache entries", &err))?;
        Ok(())
    }

    /// Read stored `ETag` for conditional `If-None-Match` revalidation.
    ///
    /// Returns `Ok(None)` when no artwork file exists on disk so callers never
    /// send a conditional request that yields `304 Not Modified` without local bytes.
    ///
    /// # Errors
    /// Returns a SQLite storage failure on query error.
    pub fn artwork_etag(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<String>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT etag, file_name FROM art_cache WHERE art_id = ?1 AND size_px = ?2 AND not_found = 0",
                params![art_id.as_str(), i64::from(size_px)],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(|err| db_err("reading art_cache etag", &err))?;
        let Some((Some(etag), Some(name))) = row else {
            return Ok(None);
        };
        let safe_name = validate_single_filename(&name)?;
        if profile.art_dir.join(safe_name).is_file() {
            Ok(Some(etag))
        } else {
            Ok(None)
        }
    }

    /// Refresh `fetched_at_ms` after receiving `304 Not Modified`.
    ///
    /// # Errors
    /// Returns a SQLite storage failure on update error.
    pub fn refresh_artwork_timestamp(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
        now_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute(
            "UPDATE art_cache SET fetched_at_ms = ?1 WHERE art_id = ?2 AND size_px = ?3 AND not_found = 0",
            params![to_i64(now_ms), art_id.as_str(), i64::from(size_px)],
        )
        .map_err(|err| db_err("refreshing art_cache timestamp", &err))?;
        Ok(())
    }

    pub(crate) fn read_cached_artwork_bytes(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<Vec<u8>>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let file_name: Option<Option<String>> = conn
            .query_row(
                "SELECT file_name FROM art_cache WHERE art_id = ?1 AND size_px = ?2 AND not_found = 0",
                params![art_id.as_str(), i64::from(size_px)],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|err| db_err("reading art_cache filename", &err))?;
        let Some(name) = file_name.flatten() else {
            return Ok(None);
        };
        let safe_name = validate_single_filename(&name)?;
        let path = profile.art_dir.join(safe_name);
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(io_err("reading artwork bytes", &err)),
        }
    }
}
