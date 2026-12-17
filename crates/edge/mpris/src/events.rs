//! Structured log events owned by `timbre-edge-mpris`.

use timbre_client_kernel::LogEvent;

/// Structured log events emitted by the MPRIS2 session-bus service.
pub mod log_events {
    use super::LogEvent;

    /// Registered the MPRIS2 object and bus name on the Linux session bus.
    pub const REGISTERED: LogEvent = LogEvent::new("mpris.registered");
    /// Session D-Bus connection or bus name registration was unavailable.
    pub const UNAVAILABLE: LogEvent = LogEvent::new("mpris.unavailable");
    /// Emitting an MPRIS2 `PropertiesChanged` or `Seeked` signal failed.
    pub const SIGNAL_FAILED: LogEvent = LogEvent::new("mpris.signal_failed");
    /// Stopped the MPRIS2 worker thread and released the session-bus name.
    pub const STOPPED: LogEvent = LogEvent::new("mpris.stopped");
}
