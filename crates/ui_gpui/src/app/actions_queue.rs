//! Queue mutation, hydration, and remote play-queue persistence actions.

use crate::app::TimbreApp;
use gpui::{Context, ScrollStrategy};
use std::sync::Arc;
use timbre_client_kernel::{PlaybackState, SavePlayQueue, Track, TrackId};

impl TimbreApp {
    pub(crate) fn action_play_track_id(&mut self, track_id: TrackId, cx: &mut Context<Self>) {
        self.state.playback.play_request_seq = self.state.playback.play_request_seq.wrapping_add(1);
        let req_seq = self.state.playback.play_request_seq;
        if let Some(track) = self.resolve_track_local(&track_id) {
            self.action_play_tracks(vec![track], 0, false, cx);
            return;
        }
        self.spawn_scoped(
            move |host| host.track_by_id(&track_id),
            move |app, loaded, cx| {
                if app.state.playback.play_request_seq != req_seq {
                    return;
                }
                match loaded {
                    Ok(Some(track)) => app.action_play_tracks(vec![track], 0, false, cx),
                    Ok(None) => {}
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    /// Resolve `track_id` locally or hydrate from the host before appending to
    /// the queue so row click handlers never clone full `Track` structs on render.
    pub(crate) fn action_add_track_id_to_queue(
        &mut self,
        track_id: TrackId,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.resolve_track_local(&track_id) {
            self.action_add_to_queue(track, cx);
            return;
        }
        self.spawn_scoped(
            move |host| host.track_by_id(&track_id),
            |app, loaded, cx| match loaded {
                Ok(Some(track)) => app.action_add_to_queue(track, cx),
                Ok(None) => {}
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    /// Start playback of `track_id` at `start_ms`, hydrating metadata via
    /// `host.track_by_id` whenever the track is absent from the in-memory catalog.
    pub(crate) fn play_or_hydrate_track_id(
        &mut self,
        track_id: TrackId,
        start_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.play_or_hydrate_track_id_mode(track_id, start_ms, false, cx);
    }

    pub(crate) fn play_or_hydrate_track_id_mode(
        &mut self,
        track_id: TrackId,
        start_ms: u64,
        auto_advance: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.resolve_track_local(&track_id) {
            self.start_playback_of_track_mode(track, start_ms, auto_advance, cx);
            return;
        }
        let expected_id = track_id.clone();
        self.spawn_scoped(
            move |host| host.track_by_id(&track_id),
            move |app, loaded, cx| {
                if app.playback.queue().current_track() != Some(&expected_id) {
                    return;
                }
                match loaded {
                    Ok(Some(track)) => {
                        if !app
                            .state
                            .catalog
                            .queue_tracks
                            .iter()
                            .any(|t| t.id == track.id)
                        {
                            app.state.catalog.queue_tracks.push(track.clone());
                            app.state.catalog.cached_queue_rows = None;
                        }
                        app.start_playback_of_track_mode(track, start_ms, auto_advance, cx);
                    }
                    Ok(None) => {}
                    Err(err) => app.route_failure(&err, cx),
                }
            },
            cx,
        );
    }

    pub(crate) fn action_add_to_queue(&mut self, track: Track, cx: &mut Context<Self>) {
        self.playback.queue_mut().add_to_queue(track.id.clone());
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        if !self
            .state
            .catalog
            .queue_tracks
            .iter()
            .any(|t| t.id == track.id)
        {
            self.state.catalog.queue_tracks.push(track);
        }
        self.state.catalog.cached_queue_rows = None;
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn action_jump_queue(&mut self, visible_index: usize, cx: &mut Context<Self>) {
        let Some(track_id) = self.playback.queue_mut().jump_to(visible_index) else {
            return;
        };
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.state.sources.reset_drm_skip_budget();
        self.play_or_hydrate_track_id(track_id, 0, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_remove_queue_at(&mut self, visible_index: usize, cx: &mut Context<Self>) {
        let removing_active = self.playback.queue().current_index() == Some(visible_index);
        if self.playback.queue_mut().remove_at(visible_index).is_none() {
            return;
        }
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        if removing_active {
            if let Some(next_id) = self.playback.queue().current_track().cloned() {
                self.play_or_hydrate_track_id(next_id, 0, cx);
            } else {
                let _ = self.host.stop();
                self.host.set_stopped_clock(0, 0);
                self.playback.clear_active_track();
                self.clear_lyrics_leaves(0, cx);
                self.state.playback.engine_has_track = false;
                self.state.playback.loading_track_key = None;
                self.state.playback.pending_seek = None;
                self.state.playback.playback_state = PlaybackState::Stopped;
                self.sync_clock_labels(0, 0, cx);
                self.sync_leaf_views(cx);
            }
        }
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn commit_queue_order_change(&mut self, cx: &mut Context<Self>) {
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.state.catalog.cached_queue_rows = None;
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn action_move_queue(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if self.playback.queue_mut().move_item(from, to) {
            self.commit_queue_order_change(cx);
        }
    }

    pub(crate) fn action_clear_queue(&mut self, cx: &mut Context<Self>) {
        let _ = self.host.stop();
        self.host.set_stopped_clock(0, 0);
        self.playback.queue_mut().set_queue(Vec::new(), None, 1);
        self.playback.clear_active_track();
        self.state.catalog.queue_tracks.clear();
        self.state.catalog.cached_queue_rows = None;
        self.state.sources.remote.autoplay.reset_session();
        self.queue_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.clear_lyrics_leaves(0, cx);
        self.state.playback.pending_resume_ms = None;
        self.state.playback.pending_seek = None;
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
        self.state.playback.awaiting_gapless_key = None;
        self.state.playback.fallback_in_flight_key = None;
        self.state.playback.loading_track_key = None;
        self.state.playback.engine_has_track = false;
        self.state.playback.pending_toggle = None;
        self.state.playback.playback_state = PlaybackState::Stopped;
        self.sync_clock_labels(0, 0, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_leaf_views(cx);
        cx.notify();
    }

    pub(crate) fn sync_play_queue_remote(&self, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let pos_ms = if self.state.playback.loading_track_key.is_some() {
            self.state.playback.elapsed_secs.saturating_mul(1_000)
        } else {
            self.effective_seek_base_ms()
        };
        let payload = SavePlayQueue {
            track_ids: self.playback.queue().visible_tracks(),
            current_index: self.playback.queue().current_index(),
            position_ms: pos_ms,
            client: Some("timbre-desktop".to_owned()),
        };
        cx.background_executor()
            .spawn(async move {
                let _ = host.save_play_queue(&payload);
            })
            .detach();
    }
}
