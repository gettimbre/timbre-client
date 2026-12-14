//! Failure codes and structured log events owned by `timbre-edge-update`.

use timbre_client_kernel::{FailureCode, LogEvent};

/// Failure codes owned by `timbre-edge-update`.
pub mod failures {
    use super::FailureCode;

    /// A URL left `https` or the GitHub host allowlist, or a redirect chain ran too long.
    pub const URL_REFUSED: FailureCode = FailureCode::new("update.url_refused");
    /// GitHub answered with an unexpected status or an unreadable body.
    pub const BAD_RESPONSE: FailureCode = FailureCode::new("update.bad_response");
    /// The release tag is not a `vMAJOR.MINOR.PATCH` version.
    pub const BAD_VERSION: FailureCode = FailureCode::new("update.bad_version");
    /// `SHA256SUMS.txt` is malformed or does not list the platform archive.
    pub const SUMS_INVALID: FailureCode = FailureCode::new("update.sums_invalid");
    /// The downloaded archive does not match its `SHA256SUMS.txt` digest.
    pub const HASH_MISMATCH: FailureCode = FailureCode::new("update.hash_mismatch");
    /// The archive holds an unsafe entry or no single executable.
    pub const ARCHIVE_INVALID: FailureCode = FailureCode::new("update.archive_invalid");
    /// Staging, swapping, or relaunching the executable failed.
    pub const INSTALL_FAILED: FailureCode = FailureCode::new("update.install_failed");
    /// A package manager owns this install, so the file is left alone.
    pub const MANAGED_INSTALL: FailureCode = FailureCode::new("update.managed_install");
    /// No prebuilt archive exists for this platform.
    pub const UNSUPPORTED_PLATFORM: FailureCode = FailureCode::new("update.unsupported_platform");
    /// The offered release is not newer than the running build.
    pub const NOT_NEWER: FailureCode = FailureCode::new("update.not_newer");
}

/// Structured log events emitted by `timbre-edge-update`.
pub mod log_events {
    use super::LogEvent;

    /// A release lookup finished (fresh answer, `304`, or redirect fallback).
    pub const CHECKED: LogEvent = LogEvent::new("update.checked");
    /// A verified executable replaced the running one.
    pub const INSTALLED: LogEvent = LogEvent::new("update.installed");
    /// Leftover `.old` executables from a previous swap were removed.
    pub const STALE_REMOVED: LogEvent = LogEvent::new("update.stale_removed");
}
