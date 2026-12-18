//! Failure codes owned by `timbre-edge-diagnostics`.

/// Failure codes owned by this crate.
pub mod failures {
    use timbre_client_kernel::FailureCode;

    /// The telemetry address is not `https`.
    pub const BAD_TELEMETRY_URL: FailureCode = FailureCode::new("diagnostics.bad_telemetry_url");
    /// The telemetry endpoint refused the report.
    pub const REPORT_REFUSED: FailureCode = FailureCode::new("diagnostics.report_refused");
}
