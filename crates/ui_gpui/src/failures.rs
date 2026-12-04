//! Failure codes owned by `timbre-ui-gpui`.

use timbre_client_kernel::FailureCode;

/// Window creation failed inside the GPUI platform host.
pub const WINDOW_OPEN_FAILED: FailureCode = FailureCode::new("ui.window_open_failed");
/// Lossless stream stalled and transitioned to Opus 160 fallback recovery.
pub const STREAM_FALLBACK: FailureCode = FailureCode::new("ui.stream_fallback");
