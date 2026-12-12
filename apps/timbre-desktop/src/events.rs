//! Desktop composition root failure codes, log events, and rolling file + stderr logger.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{
    ClientFailure, FailureCode, Level, LogEvent, Logger, RecoveryKind, Value,
};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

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
    /// Spawning a background desktop host worker thread failed.
    pub(crate) const WORKER_SPAWN_FAILED: FailureCode =
        FailureCode::new("desktop.worker_spawn_failed");
    /// Offline downloads are unsupported for remote or non-byte-range streams.
    pub(crate) const OFFLINE_UNSUPPORTED: FailureCode =
        FailureCode::new("desktop.offline_unsupported");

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
    /// Background range streaming task finished or stopped.
    pub(crate) const STREAM_FINISHED: LogEvent = LogEvent::new("desktop.stream_finished");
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
}

struct LogFileState {
    path: PathBuf,
    prev_path: PathBuf,
    file: Option<File>,
    written_bytes: u64,
}

impl LogFileState {
    fn open(data_dir: &Path) -> Self {
        let log_dir = data_dir.join("logs");
        let _ = fs::create_dir_all(&log_dir);
        let path = log_dir.join("timbre.log");
        let prev_path = log_dir.join("timbre.log.prev");
        let mut state = Self {
            path,
            prev_path,
            file: None,
            written_bytes: 0,
        };
        state.reopen();
        state
    }

    fn reopen(&mut self) {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.written_bytes = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len());
        self.file = file;
    }

    fn write_line(&mut self, line: &str) {
        let next_bytes = self
            .written_bytes
            .saturating_add(u64::try_from(line.len()).unwrap_or(u64::MAX));
        if next_bytes > MAX_LOG_BYTES {
            self.file = None;
            let _ = fs::remove_file(&self.prev_path);
            let _ = fs::rename(&self.path, &self.prev_path);
            self.reopen();
        }
        if self.file.is_none() {
            self.reopen();
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            let _ = file.flush();
            self.written_bytes = self
                .written_bytes
                .saturating_add(u64::try_from(line.len()).unwrap_or(0));
        }
    }
}

/// Compact structured rolling-file and stderr logger for the desktop binary.
pub(crate) struct DesktopLogger {
    file: Mutex<LogFileState>,
}

impl DesktopLogger {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            file: Mutex::new(LogFileState::open(data_dir)),
        }
    }
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Logger for DesktopLogger {
    fn enabled(&self, level: Level, _event: LogEvent) -> bool {
        !matches!(level, Level::Trace)
    }

    fn emit(&self, level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]) {
        use std::fmt::Write as _;
        let mut line = String::with_capacity(128);
        let _ = write!(line, "{} [{level:?}] {}", unix_secs_now(), event.as_str());
        for (key, value) in fields {
            let _ = write!(line, " {key}={value:?}");
        }
        line.push('\n');

        {
            let mut stderr = std::io::stderr().lock();
            let _ = stderr.write_all(line.as_bytes());
        }
        self.file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write_line(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopLogger, log_events};
    use std::fs;
    use timbre_client_kernel::{Level, LogValue, Logger};

    #[test]
    fn desktop_logger_persists_structured_lines_to_rolling_file() {
        let dir = std::env::temp_dir().join(format!("timbre_log_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let logger = DesktopLogger::new(&dir);
        logger.emit(
            Level::Info,
            log_events::HOST_STARTED,
            &[("ok", true.log_value())],
        );
        let contents = fs::read_to_string(dir.join("logs").join("timbre.log")).expect("log file");
        assert!(contents.contains("[Info] desktop.host_started ok=Bool(true)"));
        let _ = fs::remove_dir_all(&dir);
    }
}
