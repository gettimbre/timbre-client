//! Queue mutation, hydration, and remote play-queue persistence actions.

use crate::app::TimbreApp;
use gpui::Context;
use std::sync::Arc;
use timbre_client_kernel::{PlaybackState, SavePlayQueue, Track, TrackId};

impl TimbreApp {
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
        self.state.loading_track_key = None;
        self.state.engine_has_track = false;
        self.state.pending_toggle = None;
        self.state.playback_state = PlaybackState::Stopped;
        self.sync_clock_labels(0, 0, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_leaf_views(cx);
        cx.notify();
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
