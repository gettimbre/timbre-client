//! Typed failure codes and structured log events for `timbre-edge-local-server`.

/// Failure codes emitted by the local sidecar manager.
pub mod failures {
    use timbre_client_kernel::FailureCode;

    /// No prebuilt local server binary is available for this platform.
    pub const BINARY_MISSING: FailureCode = FailureCode::new("local_server.binary_missing");
    /// Failed to initialize the local admin user or issue a device key.
    pub const BOOTSTRAP_FAILED: FailureCode = FailureCode::new("local_server.bootstrap_failed");
    /// Failed to build or write the managed `timbre.toml` configuration.
    pub const CONFIG_FAILED: FailureCode = FailureCode::new("local_server.config_failed");
    /// Local filesystem I/O error inside the sidecar workspace.
    pub const IO: FailureCode = FailureCode::new("local_server.io");
    /// Failed to spawn the `timbre` sidecar process.
    pub const SPAWN_FAILED: FailureCode = FailureCode::new("local_server.spawn_failed");
    /// Sidecar exited early or failed to report a loopback address within timeout.
    pub const STARTUP_TIMEOUT: FailureCode = FailureCode::new("local_server.startup_timeout");
}

/// Structured log events emitted by the local sidecar manager.
pub mod log_events {
    use timbre_client_kernel::LogEvent;

    /// Local server workspace initialized and device credential issued.
    pub const BOOTSTRAPPED: LogEvent = LogEvent::new("local_server.bootstrapped");
    /// Downloading verified server or provider release artifacts from GitHub.
    pub const DOWNLOAD_STARTED: LogEvent = LogEvent::new("local_server.download_started");
    /// Optional provider plugin download skipped or degraded (server still boots).
    pub const PLUGINS_WARNING: LogEvent = LogEvent::new("local_server.plugins_warning");
    /// Refreshing the managed server after a client update failed; the installed
    /// one keeps running.
    pub const REFRESH_FAILED: LogEvent = LogEvent::new("local_server.refresh_failed");
    /// Sidecar server started and bound its ephemeral loopback port.
    pub const STARTED: LogEvent = LogEvent::new("local_server.started");
    /// Sidecar server stopped cleanly or was reaped.
    pub const STOPPED: LogEvent = LogEvent::new("local_server.stopped");
}
