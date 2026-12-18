//! Structured log events owned by `timbre-ui-gpui`.

use timbre_client_kernel::LogEvent;

/// The GPUI rendering spike window finished initializing.
#[cfg(feature = "spike")]
pub const SPIKE_WINDOW_OPENED: LogEvent = LogEvent::new("ui.spike_window_opened");
/// The main Timbre desktop application window finished initializing.
pub const APP_WINDOW_OPENED: LogEvent = LogEvent::new("ui.app_window_opened");
/// Opening the main Timbre desktop application window failed.
pub const WINDOW_OPEN_FAILED: LogEvent = LogEvent::new("ui.window_open_failed");
/// The window started or stopped rendering through a software adapter.
pub const SOFTWARE_RENDER_CHANGED: LogEvent = LogEvent::new("ui.software_render_changed");
/// User switched active client theme mode.
pub const THEME_CHANGED: LogEvent = LogEvent::new("ui.theme_changed");
/// An interactive sign-in failed below the UI (socket, browser, `DevTools`).
pub const SIGN_IN_FAILED: LogEvent = LogEvent::new("ui.sign_in_failed");
/// User triggered a recovery surface action.
pub const RECOVERY_ACTION: LogEvent = LogEvent::new("ui.recovery_action");
/// Playback transitioned into or out of Opus 160 stall fallback.
pub const STREAM_FALLBACK_STATE: LogEvent = LogEvent::new("ui.stream_fallback_state");
/// A stream failed to start or broke while playing.
pub const PLAYBACK_ERROR: LogEvent = LogEvent::new("ui.playback_error");
/// A failure reached a recovery surface.
pub const FAILURE_SHOWN: LogEvent = LogEvent::new("ui.failure_shown");
