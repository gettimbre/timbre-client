//! Playback transport controls, queue edits, track hydration, and lossless retry actions.

use crate::app::TimbreApp;
use crate::host::PlayTrackOutcome;
use crate::log_events::STREAM_FALLBACK_STATE;
use gpui::Context;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_core::StepPrevious;
use timbre_client_kernel::{
    Fallible, Level, LogValue, PlaybackState, SavePlayQueue, Track, TrackId,
};

impl TimbreApp {
    pub(crate) fn action_play_tracks(
        &mut self,
        tracks: Vec<Track>,
        start_index: usize,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) {
        if tracks.is_empty() {
            return;
        }
        let ids: Vec<TrackId> = tracks.iter().map(|t| t.id.clone()).collect();
        let seed = unix_now_ms().max(1);
        self.playback.queue_mut().set_shuffle(false, seed);
        self.playback
            .queue_mut()
            .set_queue(ids, Some(start_index.min(tracks.len() - 1)), seed);
        if shuffle {
            self.playback.queue_mut().set_shuffle(true, seed);
        }
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.state.queue_tracks = tracks;

        if let Some(active_id) = self.playback.queue().current_track().cloned() {
            self.play_or_hydrate_track_id(active_id, 0, cx);
        }
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_play_track_id(&mut self, track_id: TrackId, cx: &mut Context<Self>) {
        if let Some(track) = self.resolve_track_local(&track_id) {
            self.action_play_tracks(vec![track], 0, false, cx);
            return;
        }
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { host.track_by_id(&track_id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(Some(track)) = loaded {
                    app.action_play_tracks(vec![track], 0, false, cx);
                }
            });
        })
        .detach();
    }

    /// Start playback of `track_id` at `start_ms`, hydrating metadata via
    /// `host.track_by_id` whenever the track is not in the local 5,000-track page.
    pub(crate) fn play_or_hydrate_track_id(
        &mut self,
        track_id: TrackId,
        start_ms: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.resolve_track_local(&track_id) {
            self.start_playback_of_track(track, start_ms, cx);
            return;
        }
        let host = Arc::clone(&self.host);
        let expected_id = track_id.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { host.track_by_id(&track_id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.playback.queue().current_track() != Some(&expected_id) {
                    return;
                }
                if let Ok(Some(track)) = loaded {
                    if !app.state.queue_tracks.iter().any(|t| t.id == track.id) {
                        app.state.queue_tracks.push(track.clone());
                    }
                    app.start_playback_of_track(track, start_ms, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn action_add_to_queue(&mut self, track: Track, cx: &mut Context<Self>) {
        self.playback.queue_mut().add_to_queue(track.id.clone());
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        if !self.state.queue_tracks.iter().any(|t| t.id == track.id) {
            self.state.queue_tracks.push(track);
        }
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_jump_queue(&mut self, visible_index: usize, cx: &mut Context<Self>) {
        let Some(track_id) = self.playback.queue_mut().jump_to(visible_index) else {
            return;
        };
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.play_or_hydrate_track_id(track_id, 0, cx);
        self.sync_play_queue_remote(cx);
        cx.notify();
    }

    pub(crate) fn action_remove_queue_at(&mut self, visible_index: usize, cx: &mut Context<Self>) {
        let _ = self.playback.queue_mut().remove_at(visible_index);
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_move_queue(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if self.playback.queue_mut().move_item(from, to) {
            self.playback.clear_pending_preload();
            self.host
                .set_queue_generation(self.playback.queue().generation_id());
            self.sync_play_queue_remote(cx);
            self.persist_ui_prefs();
            cx.notify();
        }
    }

    pub(crate) fn action_clear_queue(&mut self, cx: &mut Context<Self>) {
        let _ = self.host.stop();
        self.host.set_stopped_clock(0, 0);
        self.playback.queue_mut().set_queue(Vec::new(), None, 1);
        self.playback.clear_active_track();
        self.state.queue_tracks.clear();
        self.state.has_lyrics = false;
        self.state.pending_resume_ms = None;
        self.state.awaiting_gapless_key = None;
        self.state.fallback_in_flight_key = None;
        self.sync_clock_labels(0, 0, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_leaf_views(cx);
        cx.notify();
    }

    pub(crate) fn action_toggle_play(&mut self, cx: &mut Context<Self>) {
        match self.host.clock().state() {
            PlaybackState::Playing => self.host.pause(),
            PlaybackState::Paused => self.host.play(),
            PlaybackState::Stopped | PlaybackState::Buffering => {
                let resume_ms = self.state.pending_resume_ms.take().unwrap_or(0);
                if let Some(track) = self.playback.active_track().cloned() {
                    self.start_playback_of_track(track, resume_ms, cx);
                } else if let Some(track_id) = self.playback.queue().current_track().cloned() {
                    self.play_or_hydrate_track_id(track_id, resume_ms, cx);
                }
            }
        }
        self.state.playback_state = self.host.clock().state();
        self.sync_leaf_views(cx);
        cx.notify();
    }

    pub(crate) fn action_next_track(&mut self, auto: bool, cx: &mut Context<Self>) {
        self.state.awaiting_gapless_key = None;
        let Some(next_id) = self.playback.advance_next(auto) else {
            let _ = self.host.stop();
            self.state.playback_state = PlaybackState::Stopped;
            self.sync_leaf_views(cx);
            cx.notify();
            return;
        };
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.play_or_hydrate_track_id(next_id, 0, cx);
        self.sync_play_queue_remote(cx);
        cx.notify();
    }

    pub(crate) fn action_prev_track(&mut self, cx: &mut Context<Self>) {
        self.state.awaiting_gapless_key = None;
        let pos_ms = self.host.clock().position_ms();
        match self.playback.step_previous(pos_ms) {
            StepPrevious::Empty => {}
            StepPrevious::RestartTrack(_) => self.action_seek_ms(0, cx),
            StepPrevious::Changed(prev_id) => {
                self.host
                    .set_queue_generation(self.playback.queue().generation_id());
                self.play_or_hydrate_track_id(prev_id, 0, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn action_toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        let next = !self.playback.queue().is_shuffled();
        self.playback
            .queue_mut()
            .set_shuffle(next, unix_now_ms().max(1));
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_cycle_repeat(&mut self, cx: &mut Context<Self>) {
        let next = self.playback.queue().repeat_mode().cycle();
        self.playback.queue_mut().set_repeat_mode(next);
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_seek_ms(&mut self, target_ms: u64, cx: &mut Context<Self>) {
        let dur_ms = self.active_duration_ms();
        let clamped_ms = if dur_ms > 0 {
            target_ms.min(dur_ms)
        } else {
            target_ms
        };
        self.playback.notify_seek(clamped_ms);
        if self.host.clock().state() == PlaybackState::Stopped {
            self.state.pending_resume_ms = Some(clamped_ms);
            self.host.set_stopped_clock(dur_ms, clamped_ms);
        } else {
            let seek_seq = self.host.claim_seek();
            let track_key = self.playback.active_track_key();
            let host = Arc::clone(&self.host);
            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { host.seek_ms_claimed(clamped_ms, seek_seq) })
                    .await;
                if let Err(err) = res {
                    let _ = this.update(cx, |app, cx| {
                        if app.playback.active_track_key() == track_key {
                            app.route_failure(&err, cx);
                        }
                    });
                }
            })
            .detach();
        }
        self.state.elapsed_secs = clamped_ms / 1_000;
        self.sync_clock_labels(self.state.elapsed_secs, dur_ms, cx);
        self.drawer_lyrics.update(cx, |_, cx| cx.notify());
        self.expand_lyrics.update(cx, |_, cx| cx.notify());
        self.scrubber.update(cx, |_, cx| cx.notify());
        self.expand_scrubber.update(cx, |_, cx| cx.notify());
    }

    pub(crate) fn action_set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        let clamped = self.playback.set_volume(volume);
        self.host.set_volume(clamped);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_retry_lossless(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.playback.active_track().cloned() else {
            return;
        };
        let pos_ms = self.host.clock().position_ms();
        self.playback.clear_fallback();
        self.state.fallback_in_flight_key = None;
        self.state.toast_recovery = None;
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
        let track_key = self.playback.allocate_track_key();
        // Claim `track_key` synchronously on the UI thread before spawning so
        // concurrent background tasks cannot race or overwrite a newer selection.
        self.host.claim_track_key(track_key);
        self.playback
            .set_active_track(track.clone(), track_key, start_ms);
        self.state.pending_resume_ms = None;
        self.state.awaiting_gapless_key = None;
        self.state.fallback_in_flight_key = None;
        self.state.elapsed_secs = start_ms / 1_000;
        self.state.toast_recovery = None;
        self.state.playback_state = PlaybackState::Buffering;

        let art_id = track.cover_art_id.clone();
        let _ = self.cover_image(art_id.as_ref(), true, cx);
        self.sync_clock_labels(self.state.elapsed_secs, track.duration_ms, cx);
        self.sync_leaf_views(cx);

        let host_play = Arc::clone(&self.host);
        let track_play = track.clone();
        cx.spawn(async move |this, cx| {
            let res: Fallible<PlayTrackOutcome> = cx
                .background_executor()
                .spawn(async move {
                    let outcome = host_play.play_track(&track_play, track_key, start_ms)?;
                    if matches!(outcome, PlayTrackOutcome::Started { .. }) {
                        let _ = host_play.report_now_playing(&track_play.id, start_ms);
                    }
                    Ok(outcome)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                // Drop stale results if the user already switched to another track.
                if app.playback.active_track_key() != track_key {
                    return;
                }
                match res {
                    Err(err) => app.route_failure(&err, cx),
                    Ok(PlayTrackOutcome::Started { .. }) => {
                        app.state.playback_state = PlaybackState::Playing;
                        app.sync_leaf_views(cx);
                        cx.notify();
                    }
                    Ok(PlayTrackOutcome::Superseded) => {}
                }
            });
        })
        .detach();

        self.load_lyrics_for_track(track.id, track_key, cx);
    }

    pub(crate) fn active_duration_ms(&self) -> u64 {
        let snap_dur = self.host.clock().snapshot().duration_ms;
        self.playback
            .active_track()
            .map_or(snap_dur, |t| t.duration_ms.max(snap_dur))
    }

    pub(crate) fn sync_play_queue_remote(&self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let pos_ms = self
            .state
            .pending_resume_ms
            .unwrap_or_else(|| self.host.clock().position_ms());
        let payload = SavePlayQueue {
            track_ids: self.playback.queue().visible_tracks(),
            current_index: self.playback.queue().current_index(),
            position_ms: pos_ms,
            client: Some("timbre-desktop".to_owned()),
        };
        cx.spawn(async move |_, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { host.save_play_queue(&payload) })
                .await;
        })
        .detach();
    }
}

pub(crate) fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
