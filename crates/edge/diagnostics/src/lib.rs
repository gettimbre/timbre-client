//! Rotating log files, the in-memory log tail, redacted problem reports, and
//! crash files that wait for the next start.

#![warn(missing_docs)]

mod events;
mod pending;
mod report;
mod ring;
mod rotate;
mod send;

pub use events::failures;
pub use pending::{PendingCrash, pending_crashes, store_pending};
pub use report::{ProblemReport, ReportKind, Summary, redact_json};
pub use ring::LogRing;
pub use rotate::RotatingFile;
pub use send::{TELEMETRY_URL_ENV, post_report, telemetry_url};
