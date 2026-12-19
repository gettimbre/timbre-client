//! Logs folder, copied diagnostics, and consented problem reports.

use crate::crash;
use crate::events::log_events;
use crate::host::DesktopHost;
use crate::logger::LogContext;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_core::{ReportGate, report_fingerprint};
use timbre_client_kernel::{
    Backend, ClientFailure, Fallible, Level, LogValue, PlaybackIncident, ReportOutcome, TrackId,
};
use timbre_edge_diagnostics::{
    PendingCrash, ProblemReport, pending_crashes, post_report, redact_json, telemetry_url,
};
use timbre_edge_update::CURRENT_VERSION;
use timbre_ui_gpui::host::DiagnosticsHost;

const REPORT_LOG_LINES: usize = 80;
const COPIED_LOG_LINES: usize = 200;
const MAX_BUNDLE_CHARS: usize = 60_000;

pub(crate) fn crash_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("crashes")
}

pub(crate) struct DesktopDiagnostics {
    context: Arc<LogContext>,
    crash_dir: PathBuf,
    gate_path: PathBuf,
    gate: Mutex<ReportGate>,
}

impl DesktopDiagnostics {
    pub(crate) fn new(data_dir: &Path, context: Arc<LogContext>) -> Self {
        let gate_path = data_dir.join("sent-reports.txt");
        let gate = ReportGate::from_text(&fs::read_to_string(&gate_path).unwrap_or_default());
        Self {
            context,
            crash_dir: crash_dir(data_dir),
            gate_path,
            gate: Mutex::new(gate),
        }
    }

    fn with_gate<T>(&self, edit: impl FnOnce(&mut ReportGate) -> T) -> T {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        let out = edit(&mut gate);
        let _ = fs::write(&self.gate_path, gate.to_text());
        out
    }

    /// Newest crash file name that was already offered to the user.
    fn offered_path(&self) -> PathBuf {
        self.crash_dir.join("offered.txt")
    }

    fn take_crash_offer(&self) -> usize {
        let offered = fs::read_to_string(self.offered_path()).unwrap_or_default();
        let fresh: Vec<String> = pending_crashes(&self.crash_dir)
            .iter()
            .map(PendingCrash::name)
            .filter(|name| name.as_str() > offered.as_str())
            .collect();
        if let Some(newest) = fresh.last() {
            let _ = fs::write(self.offered_path(), newest);
        }
        fresh.len()
    }
}

/// Cut to `max` characters.
fn clip(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if out.len() < text.len() {
        out.push_str("\n[cut]");
    }
    out
}

impl DesktopHost {
    fn deliver(&self, report: &ProblemReport) -> Fallible<ReportOutcome> {
        let mut outcome = ReportOutcome::NoReceiver;
        let mut failure: Option<Box<ClientFailure>> = None;
        if let Ok((_, Some(backend))) = self.active_backend() {
            match backend.submit_diagnostics_report(report.to_json()) {
                Ok(true) => outcome = ReportOutcome::Sent,
                Ok(false) => {}
                Err(err) => failure = Some(err),
            }
        }
        if let Some(endpoint) = telemetry_url() {
            let posted = self
                .updater
                .http()
                .and_then(|http| post_report(http.as_ref(), &endpoint, report.to_json()));
            match posted {
                Ok(()) => outcome = ReportOutcome::Sent,
                Err(err) => failure = Some(err),
            }
        }
        match failure {
            Some(err) if outcome != ReportOutcome::Sent => Err(err),
            _ => Ok(outcome),
        }
    }

    fn submit(&self, report: &ProblemReport, manual: bool) -> Fallible<ReportOutcome> {
        let fingerprint = report_fingerprint(&report.identity());
        let now = crash::unix_secs_now();
        let admitted = self
            .diagnostics
            .with_gate(|gate| gate.admit(fingerprint, now));
        let result = if admitted || manual {
            self.deliver(report)
        } else {
            Ok(ReportOutcome::Limited)
        };
        if admitted && !matches!(result, Ok(ReportOutcome::Sent)) {
            self.diagnostics.with_gate(|gate| gate.release(fingerprint));
        }
        let outcome = match &result {
            Ok(ReportOutcome::Sent) => "sent",
            Ok(ReportOutcome::Limited) => "limited",
            Ok(ReportOutcome::NoReceiver) => "no_receiver",
            Err(err) => err.code.as_str(),
        };
        self.logger.emit(
            Level::Info,
            log_events::PROBLEM_REPORT,
            &[
                ("outcome", outcome.log_value()),
                ("manual", manual.log_value()),
            ],
        );
        result
    }

    fn server_section(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let backend = match self.active_backend() {
            Ok((id, Some(backend))) => {
                let _ = writeln!(out, "Server: {}", id.as_str());
                backend
            }
            Ok((id, None)) => return format!("Server: {} (offline)\n", id.as_str()),
            Err(_) => return "Server: not connected\n".to_owned(),
        };
        match backend.capabilities() {
            Ok(caps) => {
                let _ = writeln!(out, "Server version: {}", caps.server_version);
            }
            Err(err) => {
                let _ = writeln!(out, "Server version: {}", err.public_message);
            }
        }
        out.push_str("\n== Plugins ==\n");
        match backend.providers() {
            Ok(providers) if providers.is_empty() => out.push_str("none\n"),
            Ok(providers) => {
                for p in providers {
                    let _ = writeln!(
                        out,
                        "{} {} health={:?} setup={:?} linked={} error={}",
                        p.id,
                        p.version,
                        p.health,
                        p.setup.setup_state,
                        p.account_linked,
                        p.setup.last_error.as_deref().unwrap_or("-"),
                    );
                }
            }
            Err(err) => {
                let _ = writeln!(out, "{}", err.public_message);
            }
        }
        out.push_str("\n== Server bundle ==\n");
        match backend.diagnostics_bundle() {
            Ok(Some(bundle)) => {
                let clean = redact_json(&bundle, &self.diagnostics.context.redactor);
                out.push_str(&clip(&clean, MAX_BUNDLE_CHARS));
                out.push('\n');
            }
            Ok(None) => out.push_str("not available on this server\n"),
            Err(err) => {
                let _ = writeln!(out, "{}", err.public_message);
            }
        }
        out
    }
}

impl DiagnosticsHost for DesktopHost {
    fn logs_dir(&self) -> Option<PathBuf> {
        Some(self.diagnostics.context.logs_dir.clone())
    }

    fn diagnostics_text(&self) -> String {
        crash::detect_os();
        let audio_line = self
            .active_device
            .read()
            .ok()
            .and_then(|g| g.clone())
            .map_or_else(
                || "none".to_owned(),
                |d| {
                    format!(
                        "{} ({}Hz, default={})",
                        d.name, d.default_sample_rate, d.is_default
                    )
                },
            );
        let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".to_owned());
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        let head = format!(
            "Timbre client {CURRENT_VERSION}\nSystem: {} ({})\nDisplay: session={session} wayland={has_wayland} x11={has_x11}\nAudio: {audio_line}\nScreen: {}\nCrash files: {}\n",
            crash::os_name(),
            std::env::consts::ARCH,
            crash::current_screen(),
            pending_crashes(&self.diagnostics.crash_dir).len(),
        );
        // The log tail is taken first: the server requests below add lines.
        let log = self
            .diagnostics
            .context
            .ring
            .tail(COPIED_LOG_LINES)
            .join("\n");
        let text = format!("{head}{}\n== Client log ==\n{log}\n", self.server_section());
        self.diagnostics.context.redactor.apply(&text)
    }

    fn export_bug_report(&self) -> Fallible<(PathBuf, String)> {
        use std::io::Write as _;
        let dir = &self.diagnostics.context.logs_dir;
        fs::create_dir_all(dir).map_err(|err| {
            Box::new(ClientFailure::new(
                crate::events::failures::DIAGNOSTICS_EXPORT_FAILED,
                timbre_client_kernel::RecoveryKind::Internal,
                format!("Could not create logs directory: {err}"),
            ))
        })?;
        let ts = crash::unix_secs_now();
        let path = dir.join(format!("timbre-bugreport-{ts}.txt"));
        let report = self.diagnostics_text();
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path).map_err(|err| {
            Box::new(ClientFailure::new(
                crate::events::failures::DIAGNOSTICS_EXPORT_FAILED,
                timbre_client_kernel::RecoveryKind::Internal,
                format!("Could not save bug report: {err}"),
            ))
        })?;
        file.write_all(report.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|err| {
                Box::new(ClientFailure::new(
                    crate::events::failures::DIAGNOSTICS_EXPORT_FAILED,
                    timbre_client_kernel::RecoveryKind::Internal,
                    format!("Could not write bug report: {err}"),
                ))
            })?;
        let issue_url = format!(
            "https://github.com/gettimbre/timbre-client/issues/new?title=Bug%20report%20(Timbre%20v{CURRENT_VERSION})&body=Attach%20the%20exported%20redacted%20timbre-bugreport-{ts}.txt%20file%20from%20your%20Timbre%20logs%20folder."
        );
        Ok((path, issue_url))
    }

    fn recent_log(&self) -> String {
        let log = self
            .diagnostics
            .context
            .ring
            .tail(REPORT_LOG_LINES)
            .join("\n");
        format!(
            "Timbre client {CURRENT_VERSION}, {} ({})\n{log}\n",
            crash::os_name(),
            std::env::consts::ARCH
        )
    }

    fn note_screen(&self, name: &str) {
        crash::note_screen(name);
    }

    fn take_stream_fault(&self, track_id: &TrackId) -> Option<Box<ClientFailure>> {
        crate::stream_fault::take(track_id)
    }

    fn take_crash_offer(&self) -> usize {
        self.diagnostics.take_crash_offer()
    }

    fn submit_pending_crashes(&self, manual: bool) -> Fallible<ReportOutcome> {
        let mut last = ReportOutcome::Sent;
        for crash in pending_crashes(&self.diagnostics.crash_dir) {
            last = self.submit(&crash.report, manual)?;
            if last == ReportOutcome::Sent {
                crash.discard();
            }
            if last == ReportOutcome::NoReceiver {
                break;
            }
        }
        Ok(last)
    }

    fn submit_playback_report(
        &self,
        incident: &PlaybackIncident,
        manual: bool,
    ) -> Fallible<ReportOutcome> {
        let context = &self.diagnostics.context;
        let report = ProblemReport::playback(
            &crash::summary(context.ring.tail(REPORT_LOG_LINES)),
            incident,
            &context.redactor,
        );
        self.submit(&report, manual)
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopDiagnostics, crash_dir};
    use crate::logger::LogContext;
    use std::fs;
    use std::sync::Arc;
    use timbre_client_kernel::Redactor;
    use timbre_edge_diagnostics::{ProblemReport, Summary, store_pending};

    #[test]
    fn a_saved_crash_is_offered_once_and_the_rate_limit_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("timbre_diag_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let open = || DesktopDiagnostics::new(&dir, Arc::new(LogContext::new(&dir)));
        let crash = |at: u64| {
            let report = ProblemReport::crash(
                &Summary::default(),
                "boom",
                "a.rs:1",
                "bt",
                &Redactor::default(),
            );
            store_pending(&crash_dir(&dir), at, &report).expect("store");
        };

        let first = open();
        assert_eq!(first.take_crash_offer(), 0);
        crash(100);
        assert_eq!(first.take_crash_offer(), 1);
        assert_eq!(open().take_crash_offer(), 0);
        crash(200);
        assert_eq!(open().take_crash_offer(), 1);

        assert!(first.with_gate(|gate| gate.admit(7, 1_000)));
        assert!(!open().with_gate(|gate| gate.admit(7, 1_001)));
        let _ = fs::remove_dir_all(&dir);
    }
}
