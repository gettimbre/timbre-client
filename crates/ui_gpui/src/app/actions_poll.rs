//! Lightweight audio event polling, zero-sample gapless promotion, T-15s
//! preload dispatch, and periodic scan-status refresh.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use gpui::Context;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_kernel::{AudioEvent, ClockSnapshot, Fallible, PlaybackState, Track, TrackId};

const SCAN_POLL_INTERVAL_TICKS: u8 = 10;

impl TimbreApp {
    pub(crate) fn poll_audio_tick(&mut self, cx: &mut Context<Self>) {
        let events = self.host.drain_audio_events();
        let snap = self.host.clock().snapshot();
        self.host.note_screen(self.state.screen_name());
        let mut dirty = self.process_audio_events(&events, snap, cx);
        if !events.is_empty() {
            dirty |= self.refresh_playback_source();
        }

        // If TrackEnded waited one tick for a gapless TrackStarted that never arrived
        // (for example because preload decoding errored), fall back to advancing now.
        if let Some(awaited_key) = self.state.playback.awaiting_gapless_key
            && !events.iter().any(|ev| {
                matches!(
                    ev,
                    AudioEvent::TrackStarted { track_key, .. }
                        | AudioEvent::TrackEnded { track_key, .. }
                        if *track_key == awaited_key
                )
            })
            && events
                .iter()
                .all(|ev| !matches!(ev, AudioEvent::TrackEnded { .. }))
        {
            self.state.playback.awaiting_gapless_key = None;
            self.action_next_track(true, cx);
            dirty = true;
        }

        let loading_active = self.state.playback.loading_track_key.is_some();
        if let Some((_, base_gen, since)) = self.state.playback.pending_seek
            && (snap.generation_id != base_gen || since.elapsed() >= Duration::from_millis(1_500))
        {
            self.state.playback.pending_seek = None;
            self.scrubber
                .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
        }

        let clock_changed = snap.position_ms != self.state.playback.last_clock_pos_ms
            || snap.generation_id != self.state.playback.last_clock_gen;
        self.state.playback.last_clock_pos_ms = snap.position_ms;
        self.state.playback.last_clock_gen = snap.generation_id;

        if !loading_active {
            let display_ms = self
                .state
                .playback
                .pending_seek
                .map_or(snap.position_ms, |(target, _, _)| target);
            let next_secs = display_ms / 1_000;
            let dur_ms = self.active_duration_ms();
            if next_secs != self.state.playback.elapsed_secs {
                self.state.playback.elapsed_secs = next_secs;
                // Repaint ONLY tiny cached ClockLabelView leaves -- never rebuild TimbreApp at 1Hz.
                self.sync_clock_labels(next_secs, dur_ms, cx);
            }
            if clock_changed {
                if snap.state != PlaybackState::Playing {
                    self.scrubber.update(cx, |_, cx| cx.notify());
                }
                // Keep visible lyrics leaves live if a Wayland frame callback
                // or state transition dropped the rAF chain; paused with an
                // unchanged clock triggers zero wakeups.
                self.notify_visible_lyrics_leaves(cx);
            }
            if self.sync_playback_state_from_clock(snap.state) {
                dirty = true;
            }

            if let Some(track_id) = self.playback.tick_scrobble(
                snap.position_ms,
                snap.generation_id,
                snap.state == PlaybackState::Playing,
            ) {
                self.submit_scrobble_bg(track_id, cx);
            }

            if snap.state == PlaybackState::Playing
                && let Some(track) = self.playback.active_track()
            {
                self.state
                    .playback
                    .stream
                    .resilience
                    .on_progress(&track.id, snap.position_ms);
            }

            if snap.state == PlaybackState::Playing
                && let Some((queue_gen, next_id)) = self
                    .playback
                    .check_preload(snap.position_ms, snap.duration_ms)
            {
                self.dispatch_gapless_preload(next_id, queue_gen, cx);
            }
        }

        if self.state.connection.busy_scanning && !self.state.connection.offline_mode {
            self.state.playback.scan_poll_ticks =
                self.state.playback.scan_poll_ticks.saturating_add(1);
            if self.state.playback.scan_poll_ticks >= SCAN_POLL_INTERVAL_TICKS {
                self.state.playback.scan_poll_ticks = 0;
                self.action_poll_scan_status(cx);
            }
        } else {
            self.state.playback.scan_poll_ticks = 0;
        }
        if !self.state.connection.offline_mode && self.state.connection.connected_server.is_some() {
            self.host.sync_provider_libraries_if_due();
        }
        self.reload_unified_if_changed(cx);

        if dirty {
            self.sync_leaf_views(cx);
            cx.notify();
        }
    }

    pub(crate) fn refresh_playback_source(&mut self) -> bool {
        let key = self.playback.active_track_key();
        let next = self.host.playback_source(key).map(|label| (key, label));
        if next == self.state.playback.playback_source {
            return false;
        }
        self.state.playback.playback_source = next;
        true
    }

    pub(crate) fn active_source_pill(&self, track: &Track) -> Option<String> {
        let (key, reported) = self.state.playback.playback_source.as_ref()?;
        if *key != self.playback.active_track_key() {
            return None;
        }
        self.state
            .sources
            .playback_source_label(&track.id, reported)
    }

    pub(crate) fn active_origin_pill(&self, track: &Track) -> String {
        self.active_source_pill(track)
            .unwrap_or_else(|| self.state.sources.track_origin_label(&track.id))
    }

    fn process_audio_events(
        &mut self,
        events: &[AudioEvent],
        snap: ClockSnapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut dirty = false;
        let gapless_started_in_batch = events.iter().any(|ev| {
            matches!(
                ev,
                AudioEvent::TrackStarted { track_key, .. }
                    if self.playback.is_pending_preload(*track_key)
            )
        });

        for &ev in events {
            match ev {
                AudioEvent::TrackStarted {
                    track_key,
                    duration_ms,
                    ..
                } => {
                    if let Some(promoted) = self.playback.promote_preloaded_track(track_key) {
                        self.state.playback.loading_track_key = None;
                        self.state.playback.engine_has_track = true;
                        self.on_gapless_track_promoted(promoted, track_key, duration_ms, cx);
                    } else if track_key == self.playback.active_track_key() {
                        self.on_active_track_started(duration_ms, snap, cx);
                    }
                    dirty = true;
                }
                AudioEvent::TrackEnded { track_key, .. } => {
                    if track_key == self.playback.active_track_key() {
                        self.handle_active_track_ended(snap, gapless_started_in_batch, cx);
                        dirty = true;
                    }
                }
                AudioEvent::StallDetected { track_key, .. } => {
                    if track_key == self.playback.active_track_key()
                        && !self.playback.is_fallback_active()
                        && self.state.playback.fallback_in_flight_key != Some(track_key)
                        && self
                            .playback
                            .active_track()
                            .is_some_and(crate::app::actions_stream::can_opus_fallback)
                    {
                        self.trigger_opus_fallback(track_key, cx);
                    }
                }
                AudioEvent::FallbackSpliced { track_key, .. } => {
                    if track_key == self.playback.active_track_key() {
                        self.playback.enter_fallback();
                        self.state.playback.fallback_in_flight_key = None;
                        dirty = true;
                    }
                }
                AudioEvent::DecoderError {
                    track_key, code, ..
                } => {
                    if track_key == self.playback.active_track_key() {
                        self.on_decoder_error(code, snap, cx);
                        dirty = true;
                    }
                }
            }
        }
        dirty
    }

    fn handle_active_track_ended(
        &mut self,
        snap: ClockSnapshot,
        gapless_started_in_batch: bool,
        cx: &mut Context<Self>,
    ) {
        // Use the PlaybackClock generation tracked by ScrobbleTracker (not the
        // audio engine's TrackEnded generation) so the final sub-180ms delta
        // before EOF is credited even when Track B started in the same poll tick.
        let (end_pos, scrobble_gen) = if gapless_started_in_batch {
            (
                self.playback
                    .active_track()
                    .map_or(snap.position_ms, |t| t.duration_ms),
                self.playback
                    .scrobble_generation_id()
                    .unwrap_or(snap.generation_id),
            )
        } else {
            (snap.position_ms, snap.generation_id)
        };
        if let Some(tid) = self.playback.tick_scrobble(end_pos, scrobble_gen, true) {
            self.submit_scrobble_bg(tid, cx);
        }
        if let Some(tid) = self.playback.complete_track_scrobble() {
            self.submit_scrobble_bg(tid, cx);
        }
        if self.state.playback.playback_state == PlaybackState::Paused {
            // Do not auto-advance or unpause when a paused seek reaches EOF.
            return;
        }
        if let Some(ended) = self.playback.active_track().cloned() {
            self.station_on_track_finished(&ended.id, end_pos, cx);
            self.autoplay_on_track_finished(&ended.id, end_pos, ended.duration_ms, cx);
        }
        if gapless_started_in_batch {
            // TrackStarted in the same batch promotes Track B seamlessly.
        } else if let Some(pending) = self.playback.pending_preload()
            && pending.queue_generation == self.playback.queue().generation_id()
        {
            self.state.playback.awaiting_gapless_key = Some(pending.track_key);
        } else {
            self.action_next_track(true, cx);
        }
    }

    fn on_gapless_track_promoted(
        &mut self,
        promoted: Track,
        track_key: u64,
        engine_duration_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.host.notify_gapless_promoted(track_key);
        self.state.playback.awaiting_gapless_key = None;
        self.state.playback.fallback_in_flight_key = None;
        self.state.clear_toast();
        self.state.playback.elapsed_secs = 0;
        self.state.playback.stream.start_ms = 0;
        self.state.playback.stream.auto_advance = true;
        self.state.playback.playback_state = PlaybackState::Playing;

        // Clear previous track lyrics synchronously before async fetch starts.
        self.clear_lyrics_leaves(track_key, cx);
        let art_id = promoted.cover_art_id.clone();
        let _ = self.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
        let dur_ms = promoted.duration_ms.max(engine_duration_ms);
        self.sync_clock_labels(0, dur_ms, cx);
        self.station_on_track_started(&promoted.id, cx);
        self.autoplay_on_track_started(&promoted.id, cx);
        self.load_lyrics_for_track(promoted.id.clone(), track_key, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();

        let host = Arc::clone(&self.host);
        let track_id = promoted.id;
        cx.background_executor()
            .spawn(async move {
                let _ = host.report_now_playing(&track_id, 0);
            })
            .detach();
    }

    fn dispatch_gapless_preload(
        &mut self,
        next_id: TrackId,
        queue_gen: u64,
        cx: &mut Context<Self>,
    ) {
        let is_offline = self.state.catalog.offline_track_ids.contains(&next_id);
        if self
            .state
            .sources
            .should_skip_prefetch(&next_id, is_offline)
        {
            return;
        }
        let active_key = self.playback.active_track_key();
        let next_key = self.playback.allocate_track_key();
        let local_track = self.resolve_track_local(&next_id);
        self.spawn_scoped(
            move |host| -> Fallible<Option<Track>> {
                let track = match local_track {
                    Some(tr) => Some(tr),
                    None => host.track_by_id(&next_id)?,
                };
                if let Some(tr) = track {
                    host.preload_next(&tr, next_key, queue_gen)?;
                    Ok(Some(tr))
                } else {
                    Ok(None)
                }
            },
            move |app, result, _| {
                if let Ok(Some(track)) = result
                    && app.playback.active_track_key() == active_key
                    && app.playback.queue().generation_id() == queue_gen
                {
                    app.playback.set_pending_preload(next_key, queue_gen, track);
                }
            },
            cx,
        );
    }

    fn sync_playback_state_from_clock(&mut self, clock_state: PlaybackState) -> bool {
        if self.state.playback.loading_track_key == Some(self.playback.active_track_key()) {
            return false;
        }
        if clock_state == PlaybackState::Stopped
            && self.state.playback.engine_has_track
            && self.host.active_output_device().is_none()
        {
            return false;
        }
        if let Some((target, since)) = self.state.playback.pending_toggle {
            if clock_state == target {
                self.state.playback.pending_toggle = None;
            } else if since.elapsed() < Duration::from_millis(600) {
                return false;
            } else {
                self.state.playback.pending_toggle = None;
            }
        }
        if clock_state != self.state.playback.playback_state {
            self.state.playback.playback_state = clock_state;
            return true;
        }
        false
    }
}
