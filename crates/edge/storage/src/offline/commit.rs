//! Atomic commit of completed `.part` downloads into content-addressed
//! `blobs/<sha256>.blob` files and the `offline_tracks` table.

use super::blobs::{
    cleanup_unreferenced_blobs, hash_file_sha256, query_job_by_id, stage_final_blob,
    validate_sha256_hex, validate_single_filename,
};
use crate::codec::encode_lyrics;
use crate::events::{db_err, failures, log_events};
use crate::store::SqliteStorage;
use crate::sync_io::to_i64;
use rusqlite::{Connection, OptionalExtension, params};
use timbre_client_kernel::{
    ArtId, ClientFailure, DownloadJob, Fallible, Level, LogValue, LyricsTrack, OfflineBundleMeta,
    RecoveryKind, ServerId,
};

impl SqliteStorage {
    /// Hash the completed `.part` file with SHA-256, verify expected byte length,
    /// stage `blobs/<sha256>.blob`, commit `offline_tracks` + delete `download_jobs`
    /// atomically, and remove `.part` only after the SQLite transaction commits.
    ///
    /// # Errors
    /// Returns `storage.download_not_found`, `storage.download_incomplete`, I/O, or SQLite failure.
    pub fn commit_download_bundle(
        &self,
        server: &ServerId,
        job_id: &str,
        artwork_id: Option<ArtId>,
        lyrics: &[LyricsTrack],
        committed_at_ms: u64,
    ) -> Fallible<OfflineBundleMeta> {
        let profile = self.profile(server)?;
        // Read job metadata under a short lock, then perform SHA-256 hashing and
        // blob staging outside the per-server SQLite lock so browse/search never stall.
        let job = {
            let conn = profile.lock_conn();
            query_job_by_id(&conn, job_id)?
        }
        .ok_or_else(|| {
            Box::new(ClientFailure::new(
                failures::DOWNLOAD_NOT_FOUND,
                RecoveryKind::NotFound,
                "Offline download job was not found.",
            ))
        })?;
        let (part_path, final_path, sha256, bytes, created_final) =
            hash_and_stage_part(&profile.blobs_dir, &job)?;
        let lyrics_json = encode_lyrics(lyrics)?;

        let (previous_sha, effective_validator, job) = {
            let mut conn = profile.lock_conn();
            let Some(current_job) = query_job_by_id(&conn, job_id)? else {
                if created_final {
                    let _ = cleanup_unreferenced_blobs(&conn, &profile.blobs_dir, &[sha256]);
                }
                return Err(Box::new(ClientFailure::new(
                    failures::DOWNLOAD_NOT_FOUND,
                    RecoveryKind::NotFound,
                    "Offline download job was cancelled before commit.",
                )));
            };
            if current_job.temp_file != job.temp_file || current_job.total_bytes != job.total_bytes
            {
                if created_final {
                    let _ = cleanup_unreferenced_blobs(&conn, &profile.blobs_dir, &[sha256]);
                }
                return Err(Box::new(ClientFailure::new(
                    failures::DOWNLOAD_INCOMPLETE,
                    RecoveryKind::Internal,
                    "Offline download job changed before commit completed.",
                )));
            }
            let mut staged_for_commit = created_final;
            if !final_path.is_file() {
                staged_for_commit |=
                    stage_final_blob(&part_path, &final_path, &profile.blobs_dir, &sha256)?;
            }
            let commit_res = commit_offline_tx(
                &mut conn,
                &current_job,
                &sha256,
                bytes,
                artwork_id.as_ref(),
                &lyrics_json,
                committed_at_ms,
            );
            let (prev_sha, eff_val) = match commit_res {
                Ok(val) => val,
                Err(err) => {
                    if staged_for_commit {
                        let _ = cleanup_unreferenced_blobs(&conn, &profile.blobs_dir, &[sha256]);
                    }
                    return Err(err);
                }
            };
            if let Some(old_sha) = prev_sha.as_ref()
                && old_sha != &sha256
            {
                cleanup_unreferenced_blobs(
                    &conn,
                    &profile.blobs_dir,
                    std::slice::from_ref(old_sha),
                )?;
            }
            (prev_sha, eff_val, current_job)
        };
        let _ = previous_sha;

        // Remove the .part file only after the SQLite transaction has durably committed.
        let _ = std::fs::remove_file(&part_path);
        if self
            .logger()
            .enabled(Level::Info, log_events::OFFLINE_COMMITTED)
        {
            self.logger().emit(
                Level::Info,
                log_events::OFFLINE_COMMITTED,
                &[
                    ("server", server.as_str().log_value()),
                    ("track_id", job.track_id.as_str().log_value()),
                    ("bytes", bytes.log_value()),
                ],
            );
        }

        Ok(OfflineBundleMeta {
            track_id: job.track_id,
            blob_sha256: sha256,
            bytes,
            validator: effective_validator,
            artwork_id,
            lyrics: lyrics.to_vec(),
            stale: false,
            committed_at_ms,
        })
    }
}

fn hash_and_stage_part(
    blobs_dir: &std::path::Path,
    job: &DownloadJob,
) -> Fallible<(std::path::PathBuf, std::path::PathBuf, String, u64, bool)> {
    let safe_temp = validate_single_filename(&job.temp_file)?;
    let part_path = blobs_dir.join(safe_temp);
    let (sha256, bytes) = hash_file_sha256(&part_path)?;
    validate_sha256_hex(&sha256)?;
    // An empty file would be served as the downloaded track from then on.
    if bytes == 0 || job.total_bytes.is_some_and(|expected| bytes != expected) {
        return Err(Box::new(
            ClientFailure::new(
                failures::DOWNLOAD_INCOMPLETE,
                RecoveryKind::Internal,
                "Downloaded file length did not match expected total bytes.",
            )
            .with_detail(format!("actual={bytes} expected={:?}", job.total_bytes)),
        ));
    }
    let final_path = blobs_dir.join(format!("{sha256}.blob"));
    let created_final = stage_final_blob(&part_path, &final_path, blobs_dir, &sha256)?;
    Ok((part_path, final_path, sha256, bytes, created_final))
}

fn commit_offline_tx(
    conn: &mut Connection,
    job: &DownloadJob,
    sha256: &str,
    bytes: u64,
    artwork_id: Option<&ArtId>,
    lyrics_json: &str,
    committed_at_ms: u64,
) -> Fallible<(Option<String>, Option<String>)> {
    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting offline commit txn", &err))?;
    let previous_sha: Option<String> = tx
        .query_row(
            "SELECT blob_sha256 FROM offline_tracks WHERE track_id = ?1",
            params![job.track_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|err| db_err("reading previous offline blob", &err))?;
    let effective_validator = match job.validator.clone() {
        Some(v) => Some(v),
        None => tx
            .query_row(
                "SELECT validator FROM tracks WHERE id = ?1",
                params![job.track_id.as_str()],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|err| db_err("reading track validator at commit", &err))?
            .flatten(),
    };

    tx.execute(
        "INSERT INTO offline_tracks (
           track_id, blob_sha256, bytes, validator, artwork_id, lyrics_json, stale, committed_at_ms
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)
         ON CONFLICT(track_id) DO UPDATE SET
           blob_sha256 = excluded.blob_sha256,
           bytes = excluded.bytes,
           validator = excluded.validator,
           artwork_id = excluded.artwork_id,
           lyrics_json = excluded.lyrics_json,
           stale = 0,
           committed_at_ms = excluded.committed_at_ms",
        params![
            job.track_id.as_str(),
            sha256,
            to_i64(bytes),
            &effective_validator,
            artwork_id.map(ArtId::as_str),
            lyrics_json,
            to_i64(committed_at_ms),
        ],
    )
    .map_err(|err| db_err("committing offline_tracks row", &err))?;
    tx.execute("DELETE FROM download_jobs WHERE id = ?1", params![&job.id])
        .map_err(|err| db_err("removing completed download_job", &err))?;
    tx.commit()
        .map_err(|err| db_err("committing offline bundle", &err))?;
    Ok((previous_sha, effective_validator))
}
