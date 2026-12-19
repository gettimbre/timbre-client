//! Desktop composition root failure codes and log events.

use timbre_client_kernel::{ClientFailure, FailureCode, LogEvent, RecoveryKind};

/// Failure codes owned by `timbre-desktop`.
pub(crate) mod failures {
    use super::{ClientFailure, FailureCode, RecoveryKind};

    /// Requested server action before establishing a server session.
    pub(crate) const NOT_CONNECTED: FailureCode = FailureCode::new("desktop.not_connected");
    /// Requested an online-only endpoint while operating in offline mode.
    pub(crate) const OFFLINE_MODE: FailureCode = FailureCode::new("desktop.offline_mode");
    /// No stored credential exists in OS keychain for a saved server.
    pub(crate) const MISSING_CREDENTIAL: FailureCode =
        FailureCode::new("desktop.missing_credential");
    /// Referenced server profile was not found in saved preferences.
    pub(crate) const SERVER_NOT_FOUND: FailureCode = FailureCode::new("desktop.server_not_found");
    /// Album or artist is missing from the local mirror while offline.
    pub(crate) const ITEM_NOT_FOUND: FailureCode = FailureCode::new("desktop.item_not_found");
    /// Server answered in a shape the request cannot produce.
    pub(crate) const UNEXPECTED_REPLY: FailureCode = FailureCode::new("desktop.unexpected_reply");
    /// A provider library pass ended before its last page.
    pub(crate) const SYNC_INCOMPLETE: FailureCode = FailureCode::new("desktop.sync_incomplete");
    /// Spawning a background desktop host worker thread failed.
    pub(crate) const WORKER_SPAWN_FAILED: FailureCode =
        FailureCode::new("desktop.worker_spawn_failed");
    /// Offline downloads are unsupported for remote or non-byte-range streams.
    pub(crate) const OFFLINE_UNSUPPORTED: FailureCode =
        FailureCode::new("desktop.offline_unsupported");
    /// Exporting a redacted bug report file to the logs folder failed.
    pub(crate) const DIAGNOSTICS_EXPORT_FAILED: FailureCode =
        FailureCode::new("desktop.diagnostics_export_failed");

    pub(crate) fn not_connected() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            NOT_CONNECTED,
            RecoveryKind::Offline,
            "Connect to a Timbre server first.",
        ))
    }

    pub(crate) fn offline_only() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            OFFLINE_MODE,
            RecoveryKind::Offline,
            "This action requires an active server connection.",
        ))
    }

    pub(crate) fn missing_credential() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            MISSING_CREDENTIAL,
            RecoveryKind::AuthRevoked,
            "Stored device credential is missing. Please reconnect this device.",
        ))
    }

    pub(crate) fn server_not_found() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            SERVER_NOT_FOUND,
            RecoveryKind::NotFound,
            "Saved server profile was not found.",
        ))
    }

    pub(crate) fn item_not_found(message: &str) -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            ITEM_NOT_FOUND,
            RecoveryKind::NotFound,
            message,
        ))
    }

    pub(crate) fn unexpected_reply(detail: &str) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                UNEXPECTED_REPLY,
                RecoveryKind::Internal,
                "The server sent an unexpected reply.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn sync_incomplete(detail: &str) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                SYNC_INCOMPLETE,
                RecoveryKind::Internal,
                "The source library could not be read to the end.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn worker_spawn_failed(name: &str, detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                WORKER_SPAWN_FAILED,
                RecoveryKind::Internal,
                format!("Failed to start desktop background worker '{name}'."),
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn offline_unsupported(message: &str) -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            OFFLINE_UNSUPPORTED,
            RecoveryKind::Internal,
            message,
        ))
    }
}

/// Structured log events owned by `timbre-desktop`.
pub(crate) mod log_events {
    use super::LogEvent;

    /// Desktop host initialized data directory and audio subsystem.
    pub(crate) const HOST_STARTED: LogEvent = LogEvent::new("desktop.host_started");
    /// Desktop host failed to initialize at startup.
    pub(crate) const HOST_START_FAILED: LogEvent = LogEvent::new("desktop.host_start_failed");
    /// Audio output subsystem could not open a hardware output device.
    pub(crate) const AUDIO_INIT_FAILED: LogEvent = LogEvent::new("desktop.audio_init_failed");
    /// Active output device disconnected and playback auto-paused.
    pub(crate) const OUTPUT_DISCONNECTED: LogEvent = LogEvent::new("desktop.output_disconnected");
    /// Connected to a Timbre server profile.
    pub(crate) const SERVER_CONNECTED: LogEvent = LogEvent::new("desktop.server_connected");
    /// Disconnected from a Timbre server profile.
    pub(crate) const SERVER_LOGOUT: LogEvent = LogEvent::new("desktop.server_logout");
    /// Keychain operation returned a non-fatal warning.
    pub(crate) const KEYCHAIN_WARNING: LogEvent = LogEvent::new("desktop.keychain_warning");
    /// A range request of the playing track failed.
    pub(crate) const STREAM_READ_FAILED: LogEvent = LogEvent::new("desktop.stream_read_failed");
    /// A problem report was sent, held back, or could not be delivered.
    pub(crate) const PROBLEM_REPORT: LogEvent = LogEvent::new("desktop.problem_report");
    /// Outbox mutation moved to dead-letter queue after 404 or 409.
    pub(crate) const OUTBOX_DEAD_LETTER: LogEvent = LogEvent::new("desktop.outbox_dead_letter");
    /// Persisting local outbox state after delivery or merge failed.
    pub(crate) const OUTBOX_SAVE_FAILED: LogEvent = LogEvent::new("desktop.outbox_save_failed");
    /// Uncaught panic captured by the desktop panic hook.
    pub(crate) const PANIC_RECORDED: LogEvent = LogEvent::new("desktop.panic_recorded");
    /// Loading local UI preferences failed.
    pub(crate) const PREFS_LOAD_FAILED: LogEvent = LogEvent::new("desktop.prefs_load_failed");
    /// Persisting local UI preferences failed.
    pub(crate) const PREFS_WRITE_FAILED: LogEvent = LogEvent::new("desktop.prefs_write_failed");
    /// Best-effort remote host operation (queue sync or logout revoke) failed.
    pub(crate) const REMOTE_OP_FAILED: LogEvent = LogEvent::new("desktop.remote_op_failed");
    /// The log writer fell behind and discarded lines.
    pub(crate) const LOG_LINES_DROPPED: LogEvent = LogEvent::new("desktop.log_lines_dropped");
    /// Background provider library sync finished or stopped on an error.
    pub(crate) const PROVIDER_SYNC: LogEvent = LogEvent::new("desktop.provider_sync");
}
