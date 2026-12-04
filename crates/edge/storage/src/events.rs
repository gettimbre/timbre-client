//! Failure codes and structured log events owned by `timbre-edge-storage`.

use timbre_client_kernel::{ClientFailure, FailureCode, LogEvent, RecoveryKind};

/// Failure codes owned by `timbre-edge-storage`.
pub mod failures {
    use super::FailureCode;

    /// Server profile identifier did not match `^[a-z0-9_-]{1,64}$`.
    pub const INVALID_SERVER_ID: FailureCode = FailureCode::new("storage.invalid_server_id");
    /// Filesystem directory, blob, or artwork I/O failed.
    pub const IO_FAILED: FailureCode = FailureCode::new("storage.io_failed");
    /// SQLite open, migration, query, or transaction failed.
    pub const DB_FAILED: FailureCode = FailureCode::new("storage.db_failed");
    /// Stored JSON payload or identifier could not be decoded.
    pub const CORRUPT_RECORD: FailureCode = FailureCode::new("storage.corrupt_record");
    /// Referenced offline download job was not found.
    pub const DOWNLOAD_NOT_FOUND: FailureCode = FailureCode::new("storage.download_not_found");
    /// Appended download chunk offset was inconsistent with the partial file.
    pub const DOWNLOAD_OFFSET_MISMATCH: FailureCode =
        FailureCode::new("storage.download_offset_mismatch");
    /// Requested download job id is already bound to a different track.
    pub const DOWNLOAD_CONFLICT: FailureCode = FailureCode::new("storage.download_conflict");
    /// Partial download file length did not match expected total bytes on commit.
    pub const DOWNLOAD_INCOMPLETE: FailureCode = FailureCode::new("storage.download_incomplete");
}

/// Structured log events emitted by `timbre-edge-storage`.
pub mod log_events {
    use super::LogEvent;

    /// A per-server SQLite WAL database was opened and migrated.
    pub const DB_OPENED: LogEvent = LogEvent::new("storage.db_opened");
    /// An offline track bundle was atomically verified and committed.
    pub const OFFLINE_COMMITTED: LogEvent = LogEvent::new("storage.offline_committed");
    /// An offline track bundle was removed along with any unreferenced blob.
    pub const OFFLINE_DELETED: LogEvent = LogEvent::new("storage.offline_deleted");
    /// A server sync domain mirror was wiped after `reset_required`.
    pub const DOMAIN_RESET: LogEvent = LogEvent::new("storage.domain_reset");
}

pub(crate) fn db_err(context: &str, err: &rusqlite::Error) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::DB_FAILED,
            RecoveryKind::Internal,
            format!("Local cache database error while {context}."),
        )
        .with_detail(err.to_string()),
    )
}

pub(crate) fn io_err(context: &str, err: &std::io::Error) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::IO_FAILED,
            RecoveryKind::Internal,
            format!("Local storage I/O error while {context}."),
        )
        .with_detail(err.to_string()),
    )
}

pub(crate) fn corrupt_err(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::CORRUPT_RECORD,
            RecoveryKind::Internal,
            "Stored local cache record is corrupted.",
        )
        .with_detail(detail),
    )
}
