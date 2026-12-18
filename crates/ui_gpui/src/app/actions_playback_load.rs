//! Track playback launch, album playback hydration, lossless retry, and active
//! duration helpers extracted from `actions_playback.rs`.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::host::PlayTrackOutcome;
use crate::log_events::STREAM_FALLBACK_STATE;
use gpui::Context;
use std::time::Instant;
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::{
    AlbumId, ClientFailure, Fallible, Level, LogValue, PlaybackState, RecoveryKind, SphereMode,
    Track, TrackId,
};

impl TimbreApp {
    pub(crate) fn action_retry_lossless(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.playback.active_track().cloned() else {
            return;
        };
        let pos_ms = self.host.clock().position_ms();
        self.playback.clear_fallback();
        self.state.playback.fallback_in_flight_key = None;
        self.state.clear_toast();
        self.host.logger().emit(
            Level::Info,
            STREAM_FALLBACK_STATE,
            &[("fallback", false.log_value())],
        );
        self.start_playback_of_track(track, pos_ms, cx);
    }

    pub(crate) fn start_playback_of_track(
        &mut self,
        track: Track,
        start_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.state.sources.reset_drm_skip_budget();
        self.start_playback_of_track_mode(track, start_ms, false, cx);
    }

    pub(crate) fn start_playback_of_track_mode(
        &mut self,
        track: Track,
        start_ms: u64,
        auto_advance: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.connection.offline_mode
            && !self.state.catalog.offline_track_ids.contains(&track.id)
        {
            self.state.show_toast(ToastRecovery {
                sphere_mode: SphereMode::Offline,
                title: "Track not downloaded".to_owned(),
                detail: "Reconnect online or play a downloaded album while offline.".to_owned(),
                actions: vec![RecoveryAction::Dismiss],
            });
            self.sync_leaf_views(cx);
            cx.notify();
            return;
        }
        if !auto_advance {
            self.state.playback.stream.resilience.reset();
            self.state.clear_toast();
        }
        self.state.playback.stream.auto_advance = auto_advance;
        self.state.playback.elapsed_secs = start_ms / 1_000;
        let track_key = self.open_stream(track.clone(), start_ms, false, cx);

        // Clear previous track lyrics synchronously before async fetch starts.
        self.clear_lyrics_leaves(track_key, cx);
        let art_id = track.cover_art_id.clone();
        let _ = self.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
        self.sync_clock_labels(self.state.playback.elapsed_secs, track.duration_ms, cx);
        self.sync_leaf_views(cx);
        self.station_on_track_started(&track.id, cx);
        self.autoplay_on_track_started(&track.id, cx);
        self.load_lyrics_for_track(track.id, track_key, cx);
    }

    /// Open the active track again after its stream broke, keeping lyrics,
    /// scrobble progress, and station feedback of the running play.
    pub(crate) fn reopen_stream(&mut self, track: Track, start_ms: u64, cx: &mut Context<Self>) {
        let _ = self.open_stream(track, start_ms, true, cx);
    }

    fn open_stream(
        &mut self,
        track: Track,
        start_ms: u64,
        reopen: bool,
        cx: &mut Context<Self>,
    ) -> u64 {
        let auto_advance = self.state.playback.stream.auto_advance;
        // Stop outgoing audio and reset the clock before claiming the new key
        // so the previous track never bleeds sound, clock ticks, or scrobbles.
        let _ = self.host.stop();
        self.host.set_stopped_clock(track.duration_ms, start_ms);

        let track_key = self.playback.allocate_track_key();
        // Claim `track_key` synchronously on the UI thread before spawning so
        // concurrent background tasks cannot race or overwrite a newer selection.
        self.host.claim_track_key(track_key);
        if reopen {
            self.playback.rekey_active_track(track_key, start_ms);
        } else {
            self.playback
                .set_active_track(track.clone(), track_key, start_ms);
        }
        self.state.playback.stream.start_ms = start_ms;
        self.state.playback.pending_resume_ms = None;
        self.state.playback.pending_seek = None;
        self.state.playback.awaiting_gapless_key = None;
        self.state.playback.fallback_in_flight_key = None;
        self.state.playback.loading_track_key = Some(track_key);
        self.state.playback.engine_has_track = false;
        self.state.playback.pending_toggle = None;
        self.state.playback.playback_state = PlaybackState::Buffering;
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));

        let failed_id = track.id.clone();
        let track_play = track;
        self.spawn_scoped(
            move |host| -> Fallible<PlayTrackOutcome> {
                let outcome = host.play_track(&track_play, track_key, start_ms)?;
                if matches!(outcome, PlayTrackOutcome::Started { .. }) {
                    let _ = host.report_now_playing(&track_play.id, start_ms);
                }
                Ok(outcome)
            },
            move |app, res, cx| {
                if app.playback.active_track_key() != track_key {
                    return;
                }
                app.state.playback.loading_track_key = None;
                match res {
                    Err(err) => {
                        app.handle_track_load_error(&failed_id, auto_advance, &err, cx);
                    }
                    Ok(PlayTrackOutcome::Started { .. }) => {
                        app.state.sources.reset_drm_skip_budget();
                        app.state.sources.unified.clear_playback_fallbacks();
                        app.state.playback.engine_has_track = true;
                        let _ = app.refresh_playback_source();
                        if app.state.playback.playback_state == PlaybackState::Paused {
                            app.host.pause();
                            app.state.playback.pending_toggle =
                                Some((PlaybackState::Paused, Instant::now()));
                        } else {
                            app.state.playback.playback_state = PlaybackState::Playing;
                        }
                        app.sync_leaf_views(cx);
                        cx.notify();
                    }
                    Ok(PlayTrackOutcome::Superseded) => {}
                }
            },
            cx,
        );
        track_key
    }

    fn handle_track_load_error(
        &mut self,
        failed_id: &TrackId,
        auto_advance: bool,
        err: &ClientFailure,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            err.recovery,
            RecoveryKind::TrackUnavailable
                | RecoveryKind::ClientDrm
                | RecoveryKind::ProviderAuthRequired
                | RecoveryKind::ServerUnreachable
        ) && let Some(next_source) = self
            .state
            .sources
            .unified
            .take_next_playback_fallback(failed_id)
        {
            self.action_play_tracks(vec![next_source], 0, false, cx);
            return;
        }
        if self.recover_load_failure(err, cx) {
            return;
        }
        let _ = self.host.stop();
        self.state.playback.engine_has_track = false;
        self.state.playback.pending_toggle = None;
        self.state.playback.playback_state = PlaybackState::Stopped;
        self.route_failure(err, cx);
        if auto_advance
            && matches!(
                err.recovery,
                RecoveryKind::ClientDrm | RecoveryKind::TrackUnavailable
            )
            && self
                .state
                .sources
                .consume_drm_skip(self.playback.queue().len())
        {
            self.action_next_track(true, cx);
        }
    }

    pub(crate) fn action_play_album(&mut self, album_id: AlbumId, cx: &mut Context<Self>) {
        self.state.playback.play_request_seq = self.state.playback.play_request_seq.wrapping_add(1);
        let req_seq = self.state.playback.play_request_seq;
        if let Some(detail) = self.state.selected_album.value()
            && detail.album.id == album_id
            && !detail.tracks.items.is_empty()
        {
            let tracks = detail.tracks.items.clone();
            self.action_play_tracks(tracks, 0, false, cx);
            return;
        }
        self.spawn_scoped(
            move |host| host.album_detail(&album_id),
            move |app, res, cx| {
                if app.state.playback.play_request_seq != req_seq {
                    return;
                }
                match res {
                    Ok(detail) => {
                        if !detail.tracks.items.is_empty() {
                            app.action_play_tracks(detail.tracks.items, 0, false, cx);
                        }
                    }
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn active_duration_ms(&self) -> u64 {
        let snap_dur = self.host.clock().snapshot().duration_ms;
        self.playback
            .active_track()
            .map_or(snap_dur, |t| t.duration_ms.max(snap_dur))
    }
}
