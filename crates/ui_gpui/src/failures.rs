//! Failure codes owned by `timbre-ui-gpui`.

use timbre_client_kernel::FailureCode;

/// Window creation failed inside the GPUI platform host.
pub const WINDOW_OPEN_FAILED: FailureCode = FailureCode::new("ui.window_open_failed");
