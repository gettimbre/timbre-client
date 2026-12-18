//! Provider station (wave) session: start from a seed or the personal wave,
//! refill the queue as it drains, and send listening feedback.

use crate::app::TimbreApp;
use crate::app::motion::SEARCH_BODY_OMEGA;
use crate::app::state::remote::StationSession;
use gpui::Context;
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{EntityKind, SphereMode, StationEvent, StationRequest, TrackId};

impl TimbreApp {
    /// Start a station on `provider` seeded by `seed`, or the personal wave for `None`.
    pub(crate) fn action_start_station(
        &mut self,
        provider: String,
        seed: Option<(String, EntityKind)>,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let request = StationRequest::start(seed.clone());
        let session = StationSession::starting(provider.clone(), seed, label);
        self.start_station_with(provider, request, session, cx);
    }

    /// Start a native station identified by its wire id (`<provider>~st.<id>`).
    pub(crate) fn action_start_native_station(
        &mut self,
        provider: String,
        station_id: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let request = StationRequest::start_station(station_id);
        let session = StationSession::starting(provider.clone(), None, label);
        self.start_station_with(provider, request, session, cx);
    }

    fn start_station_with(
        &mut self,
        provider: String,
        request: StationRequest,
        session: StationSession,
        cx: &mut Context<Self>,
    ) {
        if !self.state.sources.supports(&provider, capability::STATION) {
            return;
        }
        let remote = &mut self.state.sources.remote;
        remote.autoplay.reset_session();
        remote.station = Some(session.clone());
        remote
            .station_motion
            .trigger(10.0, 0.3, SEARCH_BODY_OMEGA, self.state.reduce_motion);
        cx.notify();
        self.spawn_scoped(
            move |host| host.provider_station(&provider, &request),
            move |app, res, cx| {
                let Some(station) = app.state.sources.remote.station.as_mut() else {
                    return;
                };
                if *station != session {
                    return;
                }
                match res {
                    Ok(batch) => {
                        let fresh = station.absorb(batch.session, batch.items);
                        if fresh.is_empty() {
                            app.state.sources.remote.station = None;
                            app.state.show_toast(ToastRecovery {
                                sphere_mode: SphereMode::Drifting,
                                title: "Nothing to play yet".to_owned(),
                                detail: "This wave returned no tracks.".to_owned(),
                                actions: vec![RecoveryAction::Dismiss],
                            });
                        } else {
                            app.action_play_remote_items(&fresh, 0, false, cx);
                        }
                    }
                    Err(err) => {
                        app.state.sources.remote.station = None;
                        app.state.sources.remote.station_motion.clear();
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// End the running station; queued tracks stay.
    pub(crate) fn action_stop_station(&mut self, cx: &mut Context<Self>) {
        self.state.sources.remote.station = None;
        self.state.sources.remote.station_motion.clear();
        cx.notify();
    }

    /// Report a started station track and refill the queue when it runs low.
    pub(crate) fn station_on_track_started(&mut self, track_id: &TrackId, cx: &mut Context<Self>) {
        let Some(station) = self.state.sources.remote.station.as_ref() else {
            return;
        };
        if !station.owns(track_id.as_str()) {
            return;
        }
        if let Some(session) = station.session.clone() {
            self.send_station_feedback(&session, StationEvent::Started, track_id.as_str(), 0, cx);
        }
        let queue = self.playback.queue();
        let remaining = queue
            .current_index()
            .map_or(0, |i| queue.len().saturating_sub(i + 1));
        if station.wants_more(remaining) {
            self.fetch_station_batch(cx);
        }
    }

    /// Report natural completion of a station track so upstream radio models learn.
    pub(crate) fn station_on_track_finished(
        &mut self,
        track_id: &TrackId,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(station) = self.state.sources.remote.station.as_mut() else {
            return;
        };
        if !station.owns(track_id.as_str()) {
            return;
        }
        let Some(session) = station.session.clone() else {
            return;
        };
        station.last_feedback = Some((track_id.as_str().to_owned(), StationEvent::Finished));
        self.send_station_feedback(
            &session,
            StationEvent::Finished,
            track_id.as_str(),
            position_ms,
            cx,
        );
    }

    /// Report a manual transport skip for an active station track unless skip
    /// or dislike feedback was already sent from the wave panel.
    pub(crate) fn station_on_manual_next(
        &mut self,
        track_id: &TrackId,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(station) = self.state.sources.remote.station.as_mut() else {
            return;
        };
        if !station.owns(track_id.as_str()) {
            return;
        }
        if matches!(
            station.feedback_for(track_id.as_str()),
            Some(StationEvent::Skip | StationEvent::Dislike)
        ) {
            return;
        }
        let Some(session) = station.session.clone() else {
            return;
        };
        station.last_feedback = Some((track_id.as_str().to_owned(), StationEvent::Skip));
        self.send_station_feedback(
            &session,
            StationEvent::Skip,
            track_id.as_str(),
            position_ms,
            cx,
        );
    }

    fn fetch_station_batch(&mut self, cx: &mut Context<Self>) {
        let Some(station) = self.state.sources.remote.station.as_mut() else {
            return;
        };
        let Some(session) = station.session.clone() else {
            return;
        };
        station.fetching = true;
        let provider = station.provider.clone();
        let request = StationRequest::next(&session);
        self.spawn_scoped(
            move |host| host.provider_station(&provider, &request),
            move |app, res, cx| {
                let Some(station) = app.state.sources.remote.station.as_mut() else {
                    return;
                };
                if station.session.as_deref() != Some(session.as_str()) {
                    return;
                }
                match res {
                    Ok(batch) => {
                        let fresh = station.absorb(batch.session, batch.items);
                        app.action_queue_remote_items(&fresh, cx);
                    }
                    Err(err) => {
                        station.fetching = false;
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn send_station_feedback(
        &self,
        session: &str,
        event: StationEvent,
        track: &str,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(provider) = self
            .state
            .sources
            .remote
            .station
            .as_ref()
            .map(|s| s.provider.clone())
        else {
            return;
        };
        let request = StationRequest::feedback(session, event, track, position_ms);
        let track = track.to_owned();
        self.spawn_scoped(
            move |host| host.provider_station(&provider, &request),
            move |app, res, cx| {
                let Err(err) = res else {
                    return;
                };
                if matches!(event, StationEvent::Started | StationEvent::Finished) {
                    return;
                }
                if let Some(station) = app.state.sources.remote.station.as_mut()
                    && station.feedback_for(&track) == Some(event)
                {
                    station.last_feedback = None;
                }
                app.route_failure(&err, cx);
                cx.notify();
            },
            cx,
        );
    }

    /// Like, dislike, or skip the playing station track; dislike and skip move on.
    pub(crate) fn action_station_feedback(&mut self, event: StationEvent, cx: &mut Context<Self>) {
        let Some(track_id) = self.playback.active_track().map(|t| t.id.clone()) else {
            return;
        };
        let reduce = self.state.reduce_motion;
        let remote = &mut self.state.sources.remote;
        let Some(station) = remote.station.as_mut() else {
            return;
        };
        let Some(session) = station.session.clone() else {
            return;
        };
        if !station.owns(track_id.as_str()) {
            return;
        }
        station.last_feedback = Some((track_id.as_str().to_owned(), event));
        remote.feedback_pulse.trigger(event, reduce);
        let position_ms = self.host.clock().position_ms();
        self.send_station_feedback(&session, event, track_id.as_str(), position_ms, cx);
        if matches!(event, StationEvent::Skip | StationEvent::Dislike) {
            self.action_next_track(false, cx);
        }
        self.sync_leaf_views(cx);
        cx.notify();
    }
}
