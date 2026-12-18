//! Failure codes owned by `timbre-ui-gpui`.

use timbre_client_kernel::FailureCode;

/// Window creation failed inside the GPUI platform host.
pub const WINDOW_OPEN_FAILED: FailureCode = FailureCode::new("ui.window_open_failed");
/// Lossless stream stalled and transitioned to Opus 160 fallback recovery.
pub const STREAM_FALLBACK: FailureCode = FailureCode::new("ui.stream_fallback");
/// Host does not implement external provider operations.
pub const PROVIDERS_UNSUPPORTED: FailureCode = FailureCode::new("ui.providers_unsupported");
/// Host does not implement self-update.
pub const UPDATES_UNSUPPORTED: FailureCode = FailureCode::new("ui.updates_unsupported");
/// The host has no way to send problem reports.
pub const REPORTS_UNSUPPORTED: FailureCode = FailureCode::new("ui.reports_unsupported");
/// Host does not implement standalone local server mode.
pub const LOCAL_UNSUPPORTED: FailureCode = FailureCode::new("ui.local_unsupported");
