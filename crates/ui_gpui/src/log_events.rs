//! Structured log events owned by `timbre-ui-gpui`.

use timbre_client_kernel::LogEvent;

/// The GPUI rendering spike window finished initializing.
pub const SPIKE_WINDOW_OPENED: LogEvent = LogEvent::new("ui.spike_window_opened");
/// User switched active client theme mode.
pub const THEME_CHANGED: LogEvent = LogEvent::new("ui.theme_changed");
