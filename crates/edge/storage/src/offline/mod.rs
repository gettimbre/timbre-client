//! Resumable atomic offline audio downloads (`download_jobs` -> `blobs/<sha256>.blob` -> `offline_tracks`).

mod blobs;
mod commit;

pub(crate) use blobs::{TempFileGuard, validate_single_filename};

use crate::codec::sha256_hex;
use crate::events::{db_err, failures, io_err};
use crate::store::SqliteStorage;
use crate::sync_io::to_i64;
use blobs::{query_job_by_id, query_job_by_track};
use rusqlite::{Connection, OptionalExtension, params};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use timbre_client_kernel::{
    ClientFailure, DownloadJob, DownloadStatus, Fallible, RecoveryKind, ServerId, TrackId,
};

impl SqliteStorage {
    /// Start a new resumable download job for `track_id`, or resume an existing one,
    /// reconciling persisted `bytes_done` against the actual `.part` file length on disk.
    ///
    /// # Errors
    /// Returns a storage error on invalid server id, filesystem, or SQLite failure.
    #[expect(
        clippy::too_many_arguments,
        reason = "download job creation captures server, job id, track id, size, etag, validator, and timestamp"
    )]
    pub fn start_or_resume_download(
        &self,
        server: &ServerId,
        job_id: &str,
        track_id: &TrackId,
        total_bytes: Option<u64>,
        etag: Option<&str>,
        validator: Option<&str>,
        now_ms: u64,
    ) -> Fallible<DownloadJob> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        if let Some(existing_by_id) = query_job_by_id(&conn, job_id)?
            && existing_by_id.track_id != *track_id
        {
            return Err(Box::new(ClientFailure::new(
                failures::DOWNLOAD_CONFLICT,
                RecoveryKind::Internal,
                "Download job id is already assigned to a different track.",
            )));
        }
        if let Some(existing) = query_job_by_track(&conn, track_id)? {
            return reconcile_existing_download(
                &conn,
                &profile.blobs_dir,
                existing,
                total_bytes,
                etag,
                validator,
                now_ms,
            );
        }

        let temp_file = format!("{}.part", sha256_hex(job_id.as_bytes()));
        let safe_temp = validate_single_filename(&temp_file)?;
        let part_path = profile.blobs_dir.join(safe_temp);
        // Always truncate on a fresh job so stale disk bytes are never reused.
        File::create(&part_path).map_err(|err| io_err("creating download .part file", &err))?;
        conn.execute(
            "INSERT INTO download_jobs (
               id, track_id, status, bytes_done, total_bytes, etag, validator, temp_file, updated_at_ms
             )
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               status = excluded.status,
               bytes_done = 0,
               total_bytes = excluded.total_bytes,
               etag = excluded.etag,
               validator = excluded.validator,
               temp_file = excluded.temp_file,
               updated_at_ms = excluded.updated_at_ms",
            params![
                job_id,
                track_id.as_str(),
                DownloadStatus::Downloading.as_str(),
                total_bytes.map(to_i64),
                etag,
                validator,
                &temp_file,
                to_i64(now_ms),
            ],
        )
        .map_err(|err| db_err("inserting download_job", &err))?;
        Ok(DownloadJob {
            id: job_id.to_owned(),
            track_id: track_id.clone(),
            status: DownloadStatus::Downloading,
            bytes_done: 0,
            total_bytes,
            etag: etag.map(str::to_owned),
            validator: validator.map(str::to_owned),
            temp_file,
            updated_at_ms: now_ms,
        })
    }

    /// Write a contiguous audio byte chunk at `offset` into the job's `.part` file and
    /// persist updated progress. Writing at `offset == 0` truncates prior bytes (for
    /// `200 OK` full restarts after an `If-Range` validator change).
    ///
    /// # Errors
    /// Returns `storage.download_not_found`, `storage.download_offset_mismatch`, or an I/O/DB error.
    #[expect(
        clippy::too_many_arguments,
        reason = "chunk append updates byte offset, payload, total length, etag, and timestamp atomically"
    )]
    pub fn append_download_chunk(
        &self,
        server: &ServerId,
        job_id: &str,
        offset: u64,
        chunk: &[u8],
        total_bytes: Option<u64>,
        etag: Option<&str>,
        now_ms: u64,
    ) -> Fallible<DownloadJob> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut job = query_job_by_id(&conn, job_id)?.ok_or_else(|| {
            Box::new(ClientFailure::new(
                failures::DOWNLOAD_NOT_FOUND,
                RecoveryKind::NotFound,
                "Offline download job was not found.",
            ))
        })?;
        if offset != 0 && offset != job.bytes_done {
            return Err(Box::new(ClientFailure::new(
                failures::DOWNLOAD_OFFSET_MISMATCH,
                RecoveryKind::Internal,
                "Download chunk offset did not match persisted progress.",
            )));
        }

        let safe_temp = validate_single_filename(&job.temp_file)?;
        let part_path = profile.blobs_dir.join(safe_temp);
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(&part_path)
            .map_err(|err| io_err("opening download .part file", &err))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|err| io_err("seeking download .part file", &err))?;
        file.write_all(chunk)
            .map_err(|err| io_err("writing download .part chunk", &err))?;
        file.sync_data()
            .map_err(|err| io_err("flushing download .part chunk", &err))?;

        let new_done = offset.saturating_add(u64::try_from(chunk.len()).unwrap_or(0));
        let (next_total, next_etag, next_validator) = if offset == 0 {
            let refreshed_validator = if etag.is_some() && job.etag.as_deref() != etag {
                conn.query_row(
                    "SELECT validator FROM tracks WHERE id = ?1",
                    params![job.track_id.as_str()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map_err(|err| db_err("reading track validator on restart", &err))?
                .flatten()
                .or_else(|| job.validator.clone())
            } else {
                job.validator.clone()
            };
            (
                total_bytes.or(job.total_bytes),
                etag.map(str::to_owned),
                refreshed_validator,
            )
        } else {
            (
                total_bytes.or(job.total_bytes),
                etag.map(str::to_owned).or_else(|| job.etag.clone()),
                job.validator.clone(),
            )
        };
        conn.execute(
            "UPDATE download_jobs
             SET status = ?1, bytes_done = ?2, total_bytes = ?3, etag = ?4, validator = ?5, updated_at_ms = ?6
             WHERE id = ?7",
            params![
                DownloadStatus::Downloading.as_str(),
                to_i64(new_done),
                next_total.map(to_i64),
                &next_etag,
                &next_validator,
                to_i64(now_ms),
                job_id,
            ],
        )
        .map_err(|err| db_err("updating download_job progress", &err))?;

        job.status = DownloadStatus::Downloading;
        job.bytes_done = new_done;
        job.total_bytes = next_total;
        job.etag = next_etag;
        job.validator = next_validator;
        job.updated_at_ms = now_ms;
        Ok(job)
    }

    /// Look up an active or failed download job for `track_id`.
    ///
    /// # Errors
    /// Returns a storage failure if SQLite cannot be queried.
    pub fn download_job(
        &self,
        server: &ServerId,
        track_id: &TrackId,
    ) -> Fallible<Option<DownloadJob>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        query_job_by_track(&conn, track_id)
    }
}

fn reconcile_existing_download(
    conn: &Connection,
    blobs_dir: &Path,
    mut existing: DownloadJob,
    total_bytes: Option<u64>,
    etag: Option<&str>,
    validator: Option<&str>,
    now_ms: u64,
) -> Fallible<DownloadJob> {
    let safe_temp = validate_single_filename(&existing.temp_file)?;
    let part_path = blobs_dir.join(safe_temp);
    let validator_changed = validator.is_some()
        && existing.validator.is_some()
        && existing.validator.as_deref() != validator;
    let etag_changed =
        etag.is_some() && existing.etag.is_some() && existing.etag.as_deref() != etag;
    let total_changed = total_bytes.is_some()
        && existing.total_bytes.is_some()
        && existing.total_bytes != total_bytes;
    let disk_len = std::fs::metadata(&part_path).map_or(0, |m| m.len());
    let exceeds_target = total_bytes.is_some_and(|t| disk_len > t);
    if validator_changed || etag_changed || total_changed || exceeds_target {
        File::create(&part_path)
            .map_err(|err| io_err("truncating stale download .part file", &err))?;
        existing.bytes_done = 0;
        existing.total_bytes = total_bytes;
        existing.etag = etag.map(str::to_owned);
        existing.validator = validator.map(str::to_owned);
    } else {
        existing.bytes_done = disk_len;
        if existing.total_bytes.is_none() {
            existing.total_bytes = total_bytes;
        }
        if existing.etag.is_none() {
            existing.etag = etag.map(str::to_owned);
        }
        if existing.validator.is_none() {
            existing.validator = validator.map(str::to_owned);
        }
    }
    conn.execute(
        "UPDATE download_jobs
         SET bytes_done = ?1, total_bytes = ?2, etag = ?3, validator = ?4, status = ?5, updated_at_ms = ?6
         WHERE id = ?7",
        params![
            to_i64(existing.bytes_done),
            existing.total_bytes.map(to_i64),
            &existing.etag,
            &existing.validator,
            DownloadStatus::Downloading.as_str(),
            to_i64(now_ms),
            &existing.id
        ],
    )
    .map_err(|err| db_err("reconciling download_jobs state", &err))?;
    existing.status = DownloadStatus::Downloading;
    existing.updated_at_ms = now_ms;
    Ok(existing)
}
