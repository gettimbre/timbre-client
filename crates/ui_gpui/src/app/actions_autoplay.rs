//! Server-side Auto-Radio (`Autoplay`) lifecycle: toggle persistence, seed and
//! tail-refill requests, listening feedback (`started`/`finished`/`skip`), and
//! preferred personal-wave launch.

use crate::app::TimbreApp;
use crate::app::state::remote::{AUTOPLAY_BATCH_LIMIT, preferred_wave_provider};
use gpui::Context;
use std::sync::Arc;
use timbre_client_core::RepeatMode;
use timbre_client_kernel::{
    AutoRadioRequest, AutoRadioTrack, PlaybackState, StationEvent, TrackId,
};

impl TimbreApp {
    /// Toggle Autoplay on or off and persist the preference.
    pub(crate) fn action_toggle_autoplay(&mut self, cx: &mut Context<Self>) {
        let next = !self.state.sources.remote.autoplay.enabled;
        self.action_set_autoplay(next, cx);
    }

    /// Set Autoplay enabled state, persisting the preference and immediately
    /// topping up a short queue when switched on.
    pub(crate) fn action_set_autoplay(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.state.sources.remote.autoplay.enabled == enabled {
            return;
        }
        self.state.sources.remote.autoplay.enabled = enabled;
        if !enabled {
            self.state.sources.remote.autoplay.reset_session();
        } else if let Some(active_id) = self.playback.active_track().map(|t| t.id.clone()) {
            self.autoplay_maybe_refill(&active_id, false, cx);
        }
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Launch the preferred linked provider's personal "My wave" station.
    pub(crate) fn action_start_preferred_wave(&mut self, cx: &mut Context<Self>) {
        let Some(provider_id) =
            preferred_wave_provider(&self.state.sources.providers).map(|p| p.id.clone())
        else {
            return;
        };
        self.action_start_station(provider_id, None, "My wave".to_owned(), cx);
    }

    /// Reset Autoplay state when a new manual queue begins, immediately seeding
    /// Auto-Radio when the user starts playback from a single track.
    pub(crate) fn autoplay_on_new_queue(
        &mut self,
        first_id: &TrackId,
        single_track: bool,
        cx: &mut Context<Self>,
    ) {
        let owned_by_station = self
            .state
            .sources
            .remote
            .station
            .as_ref()
            .is_some_and(|s| s.owns(first_id.as_str()));
        if owned_by_station {
            return;
        }
        self.state.sources.remote.autoplay.reset_session();
        if single_track {
            self.autoplay_maybe_refill(first_id, false, cx);
        }
    }

    /// Record a started track in recent history, report `started` feedback to
    /// an active Auto-Radio session, and refill the queue tail when it runs low.
    pub(crate) fn autoplay_on_track_started(&mut self, track_id: &TrackId, cx: &mut Context<Self>) {
        self.state
            .sources
            .remote
            .autoplay
            .record_played(track_id.as_str());
        if self.state.sources.remote.autoplay.owns(track_id.as_str())
            && let Some(session_id) = self.state.sources.remote.autoplay.session_id.clone()
        {
            self.send_autoplay_feedback(
                session_id,
                StationEvent::Started,
                track_id.as_str().to_owned(),
                Some(0),
                self.playback.active_track().map(|t| t.duration_ms),
                cx,
            );
        }
        self.autoplay_maybe_refill(track_id, false, cx);
    }

    /// Report natural track completion to an active Auto-Radio session.
    pub(crate) fn autoplay_on_track_finished(
        &mut self,
        track_id: &TrackId,
        position_ms: u64,
        duration_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let autoplay = &mut self.state.sources.remote.autoplay;
        if !autoplay.owns(track_id.as_str()) {
            return;
        }
        let Some(session_id) = autoplay.session_id.clone() else {
            return;
        };
        autoplay.last_feedback = Some((track_id.as_str().to_owned(), StationEvent::Finished));
        self.send_autoplay_feedback(
            session_id,
            StationEvent::Finished,
            track_id.as_str().to_owned(),
            Some(position_ms),
            Some(duration_ms),
            cx,
        );
    }

    /// Report a manual skip to an active Auto-Radio session.
    pub(crate) fn autoplay_on_manual_next(
        &mut self,
        track_id: &TrackId,
        position_ms: u64,
        duration_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let autoplay = &mut self.state.sources.remote.autoplay;
        if !autoplay.owns(track_id.as_str()) {
            return;
        }
        if matches!(
            autoplay.feedback_for(track_id.as_str()),
            Some(StationEvent::Skip | StationEvent::Dislike)
        ) {
            return;
        }
        let Some(session_id) = autoplay.session_id.clone() else {
            return;
        };
        autoplay.last_feedback = Some((track_id.as_str().to_owned(), StationEvent::Skip));
        self.send_autoplay_feedback(
            session_id,
            StationEvent::Skip,
            track_id.as_str().to_owned(),
            Some(position_ms),
            Some(duration_ms),
            cx,
        );
    }

    /// If playback reached the end of the queue while Autoplay is enabled,
    /// request a batch seeded from `last_track_id` and start playing once it lands.
    pub(crate) fn autoplay_try_continue_at_end(
        &mut self,
        last_track_id: Option<TrackId>,
        cx: &mut Context<Self>,
    ) {
        let Some(seed_id) = last_track_id else {
            return;
        };
        self.autoplay_maybe_refill(&seed_id, true, cx);
    }

    fn autoplay_maybe_refill(
        &mut self,
        seed_track_id: &TrackId,
        play_when_ready: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.connection.offline_mode || self.state.connection.connected_server.is_none() {
            return;
        }
        let queue = self.playback.queue();
        let remaining = queue
            .current_index()
            .map_or(0, |i| queue.len().saturating_sub(i + 1));
        let has_station = self.state.sources.remote.station.is_some();
        let repeat_active = queue.repeat_mode() != RepeatMode::Off;
        if !self
            .state
            .sources
            .remote
            .autoplay
            .wants_refill(remaining, has_station, repeat_active)
        {
            return;
        }

        let queue_ids: Vec<String> = queue
            .visible_tracks()
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect();
        let recent_ids = self.state.sources.remote.autoplay.recent_ids();
        let existing_session = self.state.sources.remote.autoplay.session_id.clone();
        let request = match existing_session {
            Some(session_id) => AutoRadioRequest::next(
                session_id,
                queue_ids,
                recent_ids,
                Some(AUTOPLAY_BATCH_LIMIT),
            ),
            None => AutoRadioRequest::start(
                Some(seed_track_id.as_str().to_owned()),
                queue_ids,
                recent_ids,
                Some(AUTOPLAY_BATCH_LIMIT),
            ),
        };
        let req_seq = self.state.sources.remote.autoplay.begin_request();
        self.spawn_scoped(
            move |host| host.auto_radio(&request),
            move |app, res, cx| {
                if app.state.sources.remote.autoplay.request_seq != req_seq {
                    return;
                }
                match res {
                    Ok(batch) => {
                        let visible = app.playback.queue().visible_tracks();
                        let fresh = app.state.sources.remote.autoplay.absorb(
                            batch.session_id,
                            batch.source,
                            batch.items,
                            &visible,
                        );
                        app.append_auto_radio_tracks(&fresh, play_when_ready, cx);
                    }
                    Err(_) => {
                        // Auto-Radio prefetch is non-blocking; a server without
                        // `/api/v1/radio/auto` or a transient error stays silent.
                        app.state.sources.remote.autoplay.fetching = false;
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn append_auto_radio_tracks(
        &mut self,
        items: &[AutoRadioTrack],
        play_if_stopped: bool,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let mut tracks = Vec::with_capacity(items.len());
        let mut remote_items = Vec::new();
        for item in items {
            if let Some(track) = item.to_track() {
                if track.id.is_remote() {
                    let provider_item = item.to_provider_item();
                    remote_items.push(provider_item);
                }
                tracks.push(track);
            }
        }
        if !remote_items.is_empty() {
            self.remember_entities(
                remote_items
                    .iter()
                    .map(timbre_client_kernel::ProviderItem::to_federated_entity),
            );
            let host = Arc::clone(&self.host);
            cx.background_executor()
                .spawn(async move {
                    for item in &remote_items {
                        let _ = host.remember_provider_item(item);
                    }
                })
                .detach();
        }
        if tracks.is_empty() {
            return;
        }
        let first_added_index = self.playback.queue().len();
        for track in tracks {
            self.action_add_to_queue(track, cx);
        }
        if play_if_stopped && self.state.playback.playback_state == PlaybackState::Stopped {
            self.action_jump_queue(first_added_index, cx);
        }
    }

    fn send_autoplay_feedback(
        &self,
        session_id: String,
        event: StationEvent,
        track_id: String,
        position_ms: Option<u64>,
        duration_ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let request =
            AutoRadioRequest::feedback(session_id, event, track_id, position_ms, duration_ms);
        self.spawn_scoped(
            move |host| host.auto_radio(&request),
            |_app, _res, _cx| {},
            cx,
        );
    }
}
