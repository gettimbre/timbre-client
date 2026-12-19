//! Logs, copied diagnostics, and problem reports port.

use std::path::PathBuf;
use timbre_client_kernel::{
    ClientFailure, Fallible, PlaybackIncident, RecoveryKind, ReportOutcome, TrackId,
};

/// Diagnostics operations layered onto [`super::AppHost`]; the defaults
/// describe a host without logs. Every text returned here is redacted.
pub trait DiagnosticsHost: Send + Sync {
    /// Folder with the logs of the client and of the local server.
    fn logs_dir(&self) -> Option<PathBuf> {
        None
    }

    /// Full diagnostics text (blocking: it asks the connected server).
    fn diagnostics_text(&self) -> String {
        String::new()
    }

    /// Write a strictly redacted bug-report file in the logs folder and return
    /// `(saved_path, github_issue_url)`.
    ///
    /// # Errors
    /// Returns an I/O failure if the file cannot be written.
    fn export_bug_report(&self) -> Fallible<(PathBuf, String)> {
        Err(unsupported())
    }

    /// Last log lines, for `Copy log`.
    fn recent_log(&self) -> String {
        String::new()
    }

    /// Remember which screen is open, for crash files.
    fn note_screen(&self, _name: &str) {}

    /// Why the last range request of `track_id` failed.
    fn take_stream_fault(&self, _track_id: &TrackId) -> Option<Box<ClientFailure>> {
        None
    }

    /// Crashes saved by earlier runs that have not been offered yet. Each crash
    /// is offered once.
    fn take_crash_offer(&self) -> usize {
        0
    }

    /// Send crashes saved by earlier runs. `manual` skips the rate limit.
    ///
    /// # Errors
    /// Returns the delivery failure; undelivered crashes stay saved.
    fn submit_pending_crashes(&self, _manual: bool) -> Fallible<ReportOutcome> {
        Err(unsupported())
    }

    /// Send a report about a failed stream. `manual` skips the rate limit.
    ///
    /// # Errors
    /// Returns the delivery failure.
    fn submit_playback_report(
        &self,
        _incident: &PlaybackIncident,
        _manual: bool,
    ) -> Fallible<ReportOutcome> {
        Err(unsupported())
    }
}

fn unsupported() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        crate::failures::REPORTS_UNSUPPORTED,
        RecoveryKind::Internal,
        "This build cannot send reports.",
    ))
}
