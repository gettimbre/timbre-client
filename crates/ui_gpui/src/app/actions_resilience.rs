//! Automatic reconnect, start retry, and auto-skip of broken streams. The
//! policy lives in `timbre_client_core::PlaybackResilience`.

use crate::app::TimbreApp;
use gpui::Context;
use std::time::Duration;
use timbre_client_core::{FailureStage, RecoveryAction, ResilienceStep, ToastRecovery};
use timbre_client_kernel::{
    ClientFailure, ClockSnapshot, FailureCode, PlaybackState, RecoveryKind, SphereMode,
};

/// Playhead movement that proves the stream produced sound.
const AUDIBLE_MS: u64 = 500;
/// How long the notice about a skipped track stays.
const SKIP_NOTICE: Duration = Duration::from_secs(6);

/// Failures worth another attempt. The others name a cause that a second
/// request cannot change (DRM, sign-in, missing track).
const fn is_retryable(kind: RecoveryKind) -> bool {
    matches!(
        kind,
        RecoveryKind::Internal | RecoveryKind::ServerUnreachable
    )
}

impl TimbreApp {
    /// The decoder gave up on the active track.
    pub(crate) fn on_decoder_error(
        &mut self,
        code: FailureCode,
        snap: ClockSnapshot,
        cx: &mut Context<Self>,
    ) {
        let position_ms = self
            .state
            .playback
            .pending_seek
            .map_or(snap.position_ms, |(target, _, _)| target);
        let mut failure = ClientFailure::new(
            code,
            RecoveryKind::Internal,
            "Playback encountered a stream decoding error.",
        );
        let fault = self
            .playback
            .active_track()
            .and_then(|track| self.host.take_stream_fault(&track.id));
        if let Some(fault) = fault {
            if !is_retryable(fault.recovery) {
                self.stop_failed_stream(position_ms, cx);
                self.route_failure(&fault, cx);
                return;
            }
            failure.recovery = fault.recovery;
            failure.detail = Some(fault.public_message.clone());
            failure.http_status = fault.http_status;
            failure.server_code = fault.server_code;
        }
        let moved = position_ms.abs_diff(self.state.playback.stream.start_ms) > AUDIBLE_MS;
        let stage = if moved {
            FailureStage::MidTrack
        } else {
            FailureStage::Start
        };
        self.recover_stream(&failure, stage, position_ms, cx);
    }

    fn stop_failed_stream(&mut self, position_ms: u64, cx: &mut Context<Self>) {
        let duration_ms = self.active_duration_ms();
        let _ = self.host.stop();
        self.host.set_stopped_clock(duration_ms, position_ms);
        let playback = &mut self.state.playback;
        playback.loading_track_key = None;
        playback.engine_has_track = false;
        playback.pending_toggle = None;
        playback.pending_seek = None;
        // Play continues from here even when every attempt fails.
        playback.pending_resume_ms = (position_ms > 0).then_some(position_ms);
        if playback.playback_state != PlaybackState::Paused {
            playback.playback_state = PlaybackState::Stopped;
        }
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
    }

    /// Retry, skip, or report the active track after `failure`.
    pub(crate) fn recover_stream(
        &mut self,
        failure: &ClientFailure,
        stage: FailureStage,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self.playback.active_track().cloned() else {
            return;
        };
        let paused = self.state.playback.playback_state == PlaybackState::Paused;
        // Skipping ahead cannot help while the server itself is unreachable.
        let has_next = failure.recovery == RecoveryKind::Internal
            && self
                .playback
                .peek_next_auto()
                .is_some_and(|next| next != track.id);
        let incident = self.incident_from(failure, Some(position_ms));
        let start_ms = self.state.playback.stream.start_ms;
        self.stop_failed_stream(position_ms, cx);
        if paused {
            // Pressing Play opens the stream again at this position.
            self.log_playback_error(&incident, "paused");
            return;
        }
        let step = self
            .state
            .playback
            .stream
            .resilience
            .on_failure(&track.id, stage, has_next);
        self.log_playback_error(&incident, &format!("{step:?}"));
        match step {
            ResilienceStep::Reconnect { delay_ms, .. } => {
                self.schedule_reopen(position_ms, delay_ms, cx);
            }
            ResilienceStep::RetryStart { delay_ms } => {
                self.schedule_reopen(start_ms, delay_ms, cx);
            }
            ResilienceStep::SkipToNext { delay_ms } => {
                if self.try_other_source(&track.id, cx) {
                    return;
                }
                self.auto_report(incident.clone(), cx);
                self.state.recovery.last_incident = Some(incident);
                self.schedule_skip(&track.title, failure, delay_ms, cx);
            }
            ResilienceStep::GiveUp => {
                if stage == FailureStage::Start && self.try_other_source(&track.id, cx) {
                    return;
                }
                self.auto_report(incident.clone(), cx);
                // The cause belongs to the report; routing by it would
                // replace the toast with the full-page outage screen.
                let mut shown = failure.clone();
                if failure.code.crate_prefix() == "audio_dsp" {
                    shown.recovery = RecoveryKind::Internal;
                    shown.http_status = None;
                    shown.server_code = None;
                }
                self.route_failure(&shown, cx);
                self.state.recovery.last_incident = Some(incident);
            }
        }
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Play the same song from another source named by unified search.
    fn try_other_source(
        &mut self,
        failed: &timbre_client_kernel::TrackId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(next) = self
            .state
            .sources
            .unified
            .take_next_playback_fallback(failed)
        else {
            return false;
        };
        self.action_play_tracks(vec![next], 0, false, cx);
        true
    }

    /// Show the track as buffering until `then` runs. It does not run when the
    /// user paused, picked another track, or switched servers meanwhile.
    fn after_wait(
        &mut self,
        delay_ms: u64,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let key = self.playback.active_track_key();
        let epoch = self.state.session_epoch;
        self.state.playback.loading_track_key = Some(key);
        self.state.playback.playback_state = PlaybackState::Buffering;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch || app.playback.active_track_key() != key {
                    return;
                }
                app.state.playback.loading_track_key = None;
                if app.state.playback.playback_state == PlaybackState::Buffering {
                    then(app, cx);
                }
                app.sync_leaf_views(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn schedule_reopen(&mut self, position_ms: u64, delay_ms: u64, cx: &mut Context<Self>) {
        self.after_wait(
            delay_ms,
            move |app, cx| {
                let Some(track) = app.playback.active_track().cloned() else {
                    return;
                };
                // A seek made while waiting is stored as the resume position.
                let at = app.state.playback.pending_resume_ms.unwrap_or(position_ms);
                app.reopen_stream(track, at, cx);
            },
            cx,
        );
    }

    fn schedule_skip(
        &mut self,
        title: &str,
        failure: &ClientFailure,
        delay_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let notice = format!("Skipping {title}");
        self.state.show_toast(ToastRecovery {
            sphere_mode: SphereMode::Drifting,
            title: notice.clone(),
            detail: failure.public_message.clone(),
            actions: vec![
                RecoveryAction::CopyLog,
                RecoveryAction::SendReport,
                RecoveryAction::Dismiss,
            ],
        });
        self.after_wait(delay_ms, |app, cx| app.action_next_track(true, cx), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SKIP_NOTICE).await;
            let _ = this.update(cx, |app, cx| {
                let same = app
                    .state
                    .recovery
                    .toast
                    .as_ref()
                    .is_some_and(|toast| toast.title == notice);
                if same {
                    app.state.clear_toast();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Loading the stream failed before any sound. `false` leaves the failure
    /// to the caller.
    pub(crate) fn recover_load_failure(
        &mut self,
        failure: &ClientFailure,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_retryable(failure.recovery) {
            return false;
        }
        let start_ms = self.state.playback.stream.start_ms;
        self.recover_stream(failure, FailureStage::Start, start_ms, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::is_retryable;
    use timbre_client_kernel::RecoveryKind;

    #[test]
    fn only_transient_failures_are_retried() {
        assert!(is_retryable(RecoveryKind::Internal));
        assert!(is_retryable(RecoveryKind::ServerUnreachable));
        for kind in [
            RecoveryKind::AuthRevoked,
            RecoveryKind::ClientDrm,
            RecoveryKind::TrackUnavailable,
            RecoveryKind::ProviderAuthRequired,
            RecoveryKind::NotFound,
        ] {
            assert!(!is_retryable(kind), "{kind:?}");
        }
    }
}
