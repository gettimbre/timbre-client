//! Desktop composition root failure codes, log events, and stderr logger.

use std::io::Write;
use timbre_client_kernel::{
    ClientFailure, FailureCode, Level, LogEvent, Logger, RecoveryKind, Value,
};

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
}

/// Structured log events owned by `timbre-desktop`.
pub(crate) mod log_events {
    use super::LogEvent;

    /// Desktop host initialized data directory and audio subsystem.
    pub(crate) const HOST_STARTED: LogEvent = LogEvent::new("desktop.host_started");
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
}

/// Compact structured stderr logger for the desktop binary.
pub(crate) struct DesktopLogger;

impl Logger for DesktopLogger {
    fn enabled(&self, level: Level, _event: LogEvent) -> bool {
        !matches!(level, Level::Trace)
    }

    fn emit(&self, level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]) {
        let mut stderr = std::io::stderr().lock();
        let _ = write!(stderr, "[{level:?}] {}", event.as_str());
        for (key, value) in fields {
            let _ = write!(stderr, " {key}={value:?}");
        }
        let _ = writeln!(stderr);
    }
}
