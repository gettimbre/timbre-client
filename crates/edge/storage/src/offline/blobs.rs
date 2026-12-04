//! Committed offline bundle reads, deletion, blob refcount GC, and SHA-256 hashing.

use crate::codec::decode_lyrics;
use crate::events::{corrupt_err, db_err, io_err, log_events};
use crate::store::SqliteStorage;
use crate::sync_io::from_i64;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    ArtId, DownloadJob, DownloadStatus, Fallible, Level, LogValue, OfflineBundleMeta, ServerId,
    TrackId,
};

static BLOB_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Removes a staging temporary file on drop unless disarmed after atomic rename.
pub(crate) struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    pub(crate) const fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Validate that `sha` is exactly 64 lowercase hexadecimal characters.
pub(crate) fn validate_sha256_hex(sha: &str) -> Fallible<&str> {
    if sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(sha)
    } else {
        Err(corrupt_err("stored blob SHA-256 digest is invalid"))
    }
}

/// Validate that `name` is a single normal path component containing no separators.
pub(crate) fn validate_single_filename(name: &str) -> Fallible<&str> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err(corrupt_err("stored filename contains unsafe path segments"));
    }
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(name),
        _ => Err(corrupt_err(
            "stored filename is not a single path component",
        )),
    }
}

impl SqliteStorage {
    pub(crate) fn has_offline_track_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<bool> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM offline_tracks WHERE track_id = ?1",
                params![track_id.as_str()],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|err| db_err("checking offline_tracks", &err))?;
        Ok(exists.is_some())
    }

    pub(crate) fn offline_bundle_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<OfflineBundleMeta>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let row = conn
            .query_row(
                "SELECT blob_sha256, bytes, validator, artwork_id, lyrics_json, stale, committed_at_ms
                 FROM offline_tracks WHERE track_id = ?1",
                params![track_id.as_str()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|err| db_err("reading offline_tracks", &err))?;
        let Some((blob_sha256, bytes, validator, artwork_raw, lyrics_json, stale, committed_at)) =
            row
        else {
            return Ok(None);
        };
        let artwork_id = match artwork_raw {
            Some(id) => {
                Some(ArtId::new(id).map_err(|_| corrupt_err("invalid offline artwork id"))?)
            }
            None => None,
        };
        Ok(Some(OfflineBundleMeta {
            track_id: track_id.clone(),
            blob_sha256,
            bytes: from_i64(bytes),
            validator,
            artwork_id,
            lyrics: decode_lyrics(&lyrics_json)?,
            stale: stale != 0,
            committed_at_ms: from_i64(committed_at),
        }))
    }

    pub(crate) fn mark_offline_stale_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute(
            "UPDATE offline_tracks SET stale = 1 WHERE track_id = ?1",
            params![track_id.as_str()],
        )
        .map_err(|err| db_err("marking offline track stale", &err))?;
        Ok(())
    }

    pub(crate) fn read_offline_blob_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<Vec<u8>>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let sha: Option<String> = conn
            .query_row(
                "SELECT blob_sha256 FROM offline_tracks WHERE track_id = ?1",
                params![track_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading offline blob hash", &err))?;
        let Some(sha256) = sha else {
            return Ok(None);
        };
        let sha256 = validate_sha256_hex(&sha256)?;
        let path = profile.blobs_dir.join(format!("{sha256}.blob"));
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(io_err("reading offline audio blob", &err)),
        }
    }

    pub(crate) fn delete_offline_track_inner(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let sha: Option<String> = conn
            .query_row(
                "SELECT blob_sha256 FROM offline_tracks WHERE track_id = ?1",
                params![track_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("reading offline blob before delete", &err))?;
        conn.execute(
            "DELETE FROM offline_tracks WHERE track_id = ?1",
            params![track_id.as_str()],
        )
        .map_err(|err| db_err("deleting offline_tracks row", &err))?;
        if let Some(sha256) = sha {
            cleanup_unreferenced_blobs(&conn, &profile.blobs_dir, &[sha256])?;
            if self
                .logger()
                .enabled(Level::Info, log_events::OFFLINE_DELETED)
            {
                self.logger().emit(
                    Level::Info,
                    log_events::OFFLINE_DELETED,
                    &[
                        ("server", server.as_str().log_value()),
                        ("track_id", track_id.as_str().log_value()),
                    ],
                );
            }
        }
        Ok(())
    }
}

pub(crate) fn cleanup_unreferenced_blobs(
    conn: &Connection,
    blobs_dir: &Path,
    candidates: &[String],
) -> Fallible {
    for sha in candidates {
        let sha = validate_sha256_hex(sha)?;
        let refs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_tracks WHERE blob_sha256 = ?1",
                params![sha],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|err| db_err("counting blob references", &err))?;
        if refs == 0 {
            let path = blobs_dir.join(format!("{sha}.blob"));
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                return Err(io_err("removing unreferenced offline blob", &err));
            }
        }
    }
    Ok(())
}

/// Make `final_path` exist with the contents of `part_path` WITHOUT removing `part_path`.
/// Returns `Ok(true)` if this call created `final_path`, or `Ok(false)` if it already existed.
pub(super) fn stage_final_blob(
    part_path: &Path,
    final_path: &Path,
    blobs_dir: &Path,
    sha256: &str,
) -> Fallible<bool> {
    if final_path.exists() {
        return Ok(false);
    }
    match std::fs::hard_link(part_path, final_path) {
        Ok(()) => return Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => {}
    }

    let seq = BLOB_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = blobs_dir.join(format!("{sha256}.{}.{seq}.tmp", std::process::id()));
    let mut guard = TempFileGuard::new(tmp_path.clone());
    let mut src =
        File::open(part_path).map_err(|err| io_err("opening .part for blob staging", &err))?;
    let mut dst =
        File::create(&tmp_path).map_err(|err| io_err("creating staged blob temp file", &err))?;
    std::io::copy(&mut src, &mut dst).map_err(|err| io_err("copying staged blob", &err))?;
    dst.flush()
        .map_err(|err| io_err("flushing staged blob", &err))?;
    dst.sync_data()
        .map_err(|err| io_err("syncing staged blob", &err))?;
    drop(dst);
    if final_path.exists() {
        return Ok(false);
    }
    std::fs::rename(&tmp_path, final_path)
        .map_err(|err| io_err("renaming staged offline blob", &err))?;
    guard.disarm();
    Ok(true)
}

pub(super) fn query_job_by_track(
    conn: &Connection,
    track_id: &TrackId,
) -> Fallible<Option<DownloadJob>> {
    conn.query_row(
        "SELECT id, track_id, status, bytes_done, total_bytes, etag, validator, temp_file, updated_at_ms
         FROM download_jobs WHERE track_id = ?1",
        params![track_id.as_str()],
        decode_job_row,
    )
    .optional()
    .map_err(|err| db_err("reading download_job by track", &err))?
    .transpose()
}

pub(super) fn query_job_by_id(conn: &Connection, job_id: &str) -> Fallible<Option<DownloadJob>> {
    conn.query_row(
        "SELECT id, track_id, status, bytes_done, total_bytes, etag, validator, temp_file, updated_at_ms
         FROM download_jobs WHERE id = ?1",
        params![job_id],
        decode_job_row,
    )
    .optional()
    .map_err(|err| db_err("reading download_job by id", &err))?
    .transpose()
}

fn decode_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Fallible<DownloadJob>> {
    let id: String = row.get(0)?;
    let track_raw: String = row.get(1)?;
    let status_raw: String = row.get(2)?;
    let bytes_done: i64 = row.get(3)?;
    let total_bytes: Option<i64> = row.get(4)?;
    let etag: Option<String> = row.get(5)?;
    let validator: Option<String> = row.get(6)?;
    let temp_file: String = row.get(7)?;
    let updated_at_ms: i64 = row.get(8)?;

    let parsed = (|| {
        let track_id = TrackId::new(track_raw).map_err(|_| corrupt_err("invalid job track id"))?;
        let status = DownloadStatus::parse(&status_raw)
            .ok_or_else(|| corrupt_err("invalid download status"))?;
        Ok(DownloadJob {
            id,
            track_id,
            status,
            bytes_done: from_i64(bytes_done),
            total_bytes: total_bytes.map(from_i64),
            etag,
            validator,
            temp_file,
            updated_at_ms: from_i64(updated_at_ms),
        })
    })();
    Ok(parsed)
}

pub(super) fn hash_file_sha256(path: &Path) -> Fallible<(String, u64)> {
    let mut file =
        File::open(path).map_err(|err| io_err("opening .part file for SHA-256", &err))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| io_err("reading .part file for SHA-256", &err))?;
        if n == 0 {
            break;
        }
        if let Some(slice) = buf.get(..n) {
            hasher.update(slice);
            total = total.saturating_add(u64::try_from(n).unwrap_or(0));
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push(hex_nibble(byte >> 4));
        hex.push(hex_nibble(byte & 0x0f));
    }
    Ok((hex, total))
}

fn hex_nibble(v: u8) -> char {
    match v {
        0..=9 => char::from(b'0' + v),
        10..=15 => char::from(b'a' + (v - 10)),
        _ => '0',
    }
}
