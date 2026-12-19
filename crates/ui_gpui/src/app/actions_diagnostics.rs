//! Copy log, copy diagnostics, open the logs folder, and consented reports.

use crate::app::TimbreApp;
use crate::app::state::format_audio_tag;
use crate::log_events::{FAILURE_SHOWN, PLAYBACK_ERROR};
use gpui::{ClipboardItem, Context};
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, PlaybackIncident, ReportOutcome, SphereMode,
};

/// What a report holds, shown next to the switch and in the crash offer.
pub(crate) const REPORT_CONTENTS: &str = "Sent to your Timbre server (and to \
    TIMBRE_TELEMETRY_URL when that is set): the error, track id, \
    source, app and system version, and recent log lines. Keys, cookies, passwords, and your \
    user name are removed first.";

/// Line shown after a manual report.
pub(crate) fn outcome_text(result: &Fallible<ReportOutcome>) -> (&'static str, String) {
    match result {
        Ok(ReportOutcome::Sent) => ("Report sent", "Thank you.".to_owned()),
        Ok(ReportOutcome::Limited) => (
            "Already reported",
            "This problem was reported a short while ago.".to_owned(),
        ),
        Ok(ReportOutcome::NoReceiver) => (
            "This server does not accept reports",
            "Use Copy log and send the text yourself.".to_owned(),
        ),
        Err(err) => ("Report was not sent", err.public_message.clone()),
    }
}

impl TimbreApp {
    pub(crate) fn log_failure_shown(&self, failure: &ClientFailure) {
        self.host.logger().emit(
            Level::Warn,
            FAILURE_SHOWN,
            &[
                ("code", failure.code.as_str().log_value()),
                ("http_status", failure.http_status.unwrap_or(0).log_value()),
                (
                    "server_code",
                    failure.server_code.as_deref().unwrap_or("").log_value(),
                ),
                ("message", failure.public_message.as_str().log_value()),
                (
                    "detail",
                    failure.detail.as_deref().unwrap_or("").log_value(),
                ),
            ],
        );
    }

    /// Facts about `failure` and the active track. `position_ms` is the
    /// playhead when the caller already stopped the engine.
    pub(crate) fn incident_from(
        &self,
        failure: &ClientFailure,
        position_ms: Option<u64>,
    ) -> PlaybackIncident {
        let track = self.playback.active_track();
        let mut message = failure.public_message.clone();
        if let Some(detail) = failure.detail.as_deref() {
            message.push_str(": ");
            message.push_str(detail);
        }
        PlaybackIncident {
            track_id: track.map_or_else(String::new, |t| t.id.as_str().to_owned()),
            provider: track.map_or_else(String::new, |t| {
                self.active_source_pill(t)
                    .unwrap_or_else(|| t.id.provider_id().unwrap_or("local").to_owned())
            }),
            codec: track
                .and_then(|t| format_audio_tag(t, self.playback.is_fallback_active()))
                .unwrap_or_default(),
            position_ms: position_ms.unwrap_or_else(|| self.effective_seek_base_ms()),
            duration_ms: track.map_or(0, |t| t.duration_ms),
            http_status: failure.http_status,
            code: failure.code.as_str().to_owned(),
            server_code: failure.server_code.clone(),
            message,
            retries: 0,
        }
    }

    pub(crate) fn log_playback_error(&self, incident: &PlaybackIncident, next_step: &str) {
        self.host.logger().emit(
            Level::Error,
            PLAYBACK_ERROR,
            &[
                ("track_id", incident.track_id.as_str().log_value()),
                ("provider", incident.provider.as_str().log_value()),
                ("codec", incident.codec.as_str().log_value()),
                ("position_ms", incident.position_ms.log_value()),
                ("http_status", incident.http_status.unwrap_or(0).log_value()),
                ("code", incident.code.as_str().log_value()),
                (
                    "server_code",
                    incident.server_code.as_deref().unwrap_or("").log_value(),
                ),
                ("message", incident.message.as_str().log_value()),
                ("next", next_step.log_value()),
            ],
        );
    }

    /// Send `incident` only when the user turned automatic reports on.
    pub(crate) fn auto_report(&self, incident: PlaybackIncident, cx: &Context<Self>) {
        if self.state.auto_report != Some(true) {
            return;
        }
        let host = std::sync::Arc::clone(&self.host);
        cx.background_executor()
            .spawn(async move {
                let _ = host.submit_playback_report(&incident, false);
            })
            .detach();
    }

    pub(crate) fn action_copy_log(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.host.recent_log()));
        if let Some(toast) = self.state.recovery.toast.as_mut() {
            "Log copied to the clipboard.".clone_into(&mut toast.detail);
            toast.actions.retain(|a| *a != RecoveryAction::CopyLog);
        }
        cx.notify();
    }

    fn report_toast(&mut self, result: &Fallible<ReportOutcome>, cx: &mut Context<Self>) {
        let (title, mut detail) = outcome_text(result);
        let mut actions = vec![RecoveryAction::Dismiss];
        match result {
            Ok(ReportOutcome::Sent) if self.state.auto_report.is_none() => {
                "Send reports like this automatically from now on?".clone_into(&mut detail);
                actions.insert(0, RecoveryAction::EnableAutoReport);
            }
            Ok(ReportOutcome::Sent | ReportOutcome::Limited) => {}
            _ => actions.insert(0, RecoveryAction::CopyLog),
        }
        self.state.show_toast(ToastRecovery {
            sphere_mode: SphereMode::Exploring,
            title: title.to_owned(),
            detail,
            actions,
        });
        cx.notify();
    }

    pub(crate) fn action_send_report(&mut self, cx: &mut Context<Self>) {
        let Some(incident) = self.state.recovery.last_incident.clone() else {
            return;
        };
        self.spawn_scoped(
            move |host| host.submit_playback_report(&incident, true),
            |app, res, cx| app.report_toast(&res, cx),
            cx,
        );
    }

    pub(crate) fn action_send_crashes(&mut self, cx: &mut Context<Self>) {
        self.state.clear_toast();
        self.spawn_scoped(
            |host| host.submit_pending_crashes(true),
            |app, res, cx| app.report_toast(&res, cx),
            cx,
        );
        cx.notify();
    }

    /// After connecting: send saved crashes when allowed, or offer it once.
    pub(crate) fn handle_saved_crashes(&mut self, cx: &mut Context<Self>) {
        match self.state.auto_report {
            Some(true) => {
                let host = std::sync::Arc::clone(&self.host);
                cx.background_executor()
                    .spawn(async move {
                        let _ = host.submit_pending_crashes(false);
                    })
                    .detach();
            }
            Some(false) => {}
            None => self.spawn_scoped(
                |host| host.take_crash_offer(),
                |app, crashes, cx| {
                    if crashes == 0 {
                        return;
                    }
                    app.state.show_toast(ToastRecovery {
                        sphere_mode: SphereMode::Drifting,
                        title: "Timbre closed unexpectedly last time".to_owned(),
                        detail: REPORT_CONTENTS.to_owned(),
                        actions: vec![
                            RecoveryAction::SendCrashReport,
                            RecoveryAction::EnableAutoReport,
                            RecoveryAction::Dismiss,
                        ],
                    });
                    cx.notify();
                },
                cx,
            ),
        }
    }

    pub(crate) fn action_set_auto_report(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.state.auto_report == Some(enabled) {
            return;
        }
        self.state.auto_report = Some(enabled);
        self.persist_ui_prefs();
        if enabled && self.state.connection.connected_server.is_some() {
            self.handle_saved_crashes(cx);
        }
        cx.notify();
    }

    pub(crate) fn action_open_logs(&mut self, cx: &mut Context<Self>) {
        match self.host.logs_dir() {
            Some(dir) if dir.is_dir() => {
                cx.open_with_system(&dir);
                self.state.recovery.diagnostics_note = None;
            }
            _ => {
                self.state.recovery.diagnostics_note = Some("There are no logs yet.".to_owned());
            }
        }
        cx.notify();
    }

    pub(crate) fn action_copy_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.state.recovery.collecting_diagnostics {
            return;
        }
        self.state.recovery.collecting_diagnostics = true;
        self.state.recovery.diagnostics_note = None;
        self.state.recovery.diagnostics_issue_url = None;
        self.spawn_scoped(
            |host| host.diagnostics_text(),
            |app, text, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                app.state.recovery.collecting_diagnostics = false;
                app.state.recovery.diagnostics_note =
                    Some("Diagnostics copied to the clipboard.".to_owned());
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    pub(crate) fn action_export_bug_report(&mut self, cx: &mut Context<Self>) {
        if self.state.recovery.collecting_diagnostics {
            return;
        }
        self.state.recovery.collecting_diagnostics = true;
        self.state.recovery.diagnostics_note = None;
        self.state.recovery.diagnostics_issue_url = None;
        self.spawn_scoped(
            |host| host.export_bug_report(),
            |app, res, cx| {
                app.state.recovery.collecting_diagnostics = false;
                match res {
                    Ok((path, issue_url)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(issue_url.clone()));
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("timbre-bugreport.txt");
                        app.state.recovery.diagnostics_note = Some(format!(
                            "Saved redacted {name} in logs folder; GitHub Issue link copied."
                        ));
                        app.state.recovery.diagnostics_issue_url = Some(issue_url);
                    }
                    Err(err) => {
                        app.state.recovery.diagnostics_note = Some(err.public_message);
                    }
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::outcome_text;
    use timbre_client_kernel::ReportOutcome;

    #[test]
    fn a_server_without_the_route_is_named_and_points_to_copy_log() {
        let (title, detail) = outcome_text(&Ok(ReportOutcome::NoReceiver));
        assert!(title.contains("does not accept"));
        assert!(detail.contains("Copy log"));
        assert_eq!(outcome_text(&Ok(ReportOutcome::Sent)).0, "Report sent");
    }
}
