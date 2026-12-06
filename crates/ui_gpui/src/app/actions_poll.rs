//! Lightweight audio event polling, zero-sample gapless promotion, T-15s
//! preload dispatch, scrobble submission, lyrics fetch, Opus 160 fallback, and
//! periodic scan-status refresh.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use crate::app::art_cache::ArtSize;
use crate::failures::STREAM_FALLBACK;
use crate::log_events::STREAM_FALLBACK_STATE;
use gpui::Context;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::{LyricsEngine, RecoveryContext, RecoveryRouter, RecoverySurface};
use timbre_client_kernel::{
    ClientFailure, ClockSnapshot, Fallible, Level, LogValue, LyricsTrack, PlaybackState,
    RecoveryKind, Track, TrackId,
};
use timbre_edge_audio_dsp::AudioEvent;

const SCAN_POLL_INTERVAL_TICKS: u8 = 10;

impl TimbreApp {
    pub(crate) fn load_lyrics_for_track(
        &self,
        track_id: TrackId,
        track_key: u64,
        cx: &mut Context<Self>,
    ) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let tracks = cx
                .background_executor()
                .spawn(async move { host.track_lyrics(&track_id).unwrap_or_default() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.playback.active_track_key() != track_key {
                    return;
                }
                let chosen = tracks
                    .iter()
                    .find(|t| t.synced && !t.lines.is_empty())
                    .or_else(|| tracks.iter().find(|t| !t.lines.is_empty()))
                    .cloned();
                app.state.has_lyrics = chosen.is_some();
                let engine = Arc::new(LyricsEngine::new(chosen.unwrap_or(LyricsTrack {
                    language: None,
                    description: None,
                    synced: false,
                    lines: Vec::new(),
                })));
                app.drawer_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, Arc::clone(&engine), cx));
                app.expand_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, engine, cx));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn poll_audio_tick(&mut self, cx: &mut Context<Self>) {
        let events = self.host.drain_audio_events();
        let snap = self.host.clock().snapshot();
        let mut dirty = self.process_audio_events(&events, snap, cx);

        // If TrackEnded waited one tick for a gapless TrackStarted that never arrived
        // (for example because preload decoding errored), fall back to advancing now.
        if let Some(awaited_key) = self.state.awaiting_gapless_key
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
            self.state.awaiting_gapless_key = None;
            self.action_next_track(true, cx);
            dirty = true;
        }

        let next_secs = snap.position_ms / 1_000;
        let dur_ms = self.active_duration_ms();
        if next_secs != self.state.elapsed_secs {
            self.state.elapsed_secs = next_secs;
            // Repaint ONLY tiny cached ClockLabelView leaves -- never rebuild TimbreApp at 1Hz.
            self.sync_clock_labels(next_secs, dur_ms, cx);
        }
        if self.sync_playback_state_from_clock(snap.state) {
            dirty = true;
        }

        if let Some(track_id) = self.playback.tick_scrobble(
            snap.position_ms,
            snap.generation_id,
            snap.state == PlaybackState::Playing,
        ) {
            self.submit_scrobble_bg(track_id);
        }

        if snap.state == PlaybackState::Playing
            && let Some((queue_gen, next_id)) = self
                .playback
                .check_preload(snap.position_ms, snap.duration_ms)
        {
            self.dispatch_gapless_preload(next_id, queue_gen, cx);
        }

        if self.state.busy_scanning && !self.state.offline_mode {
            self.state.scan_poll_ticks = self.state.scan_poll_ticks.saturating_add(1);
            if self.state.scan_poll_ticks >= SCAN_POLL_INTERVAL_TICKS {
                self.state.scan_poll_ticks = 0;
                self.action_poll_scan_status(cx);
            }
        } else {
            self.state.scan_poll_ticks = 0;
        }

        if dirty {
            self.sync_leaf_views(cx);
            cx.notify();
        }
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
                        self.state.loading_track_key = None;
                        self.state.engine_has_track = true;
                        self.on_gapless_track_promoted(promoted, track_key, duration_ms, cx);
                    } else if track_key == self.playback.active_track_key() {
                        self.on_active_track_started(duration_ms, snap, cx);
                    }
                    dirty = true;
                }
                AudioEvent::TrackEnded { track_key, .. } => {
                    if track_key == self.playback.active_track_key() {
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
                        if let Some(tid) = self.playback.tick_scrobble(end_pos, scrobble_gen, true)
                        {
                            self.submit_scrobble_bg(tid);
                        }
                        if let Some(tid) = self.playback.complete_track_scrobble() {
                            self.submit_scrobble_bg(tid);
                        }
                        if gapless_started_in_batch {
                            // TrackStarted in the same batch promotes Track B seamlessly.
                        } else if let Some(pending) = self.playback.pending_preload()
                            && pending.queue_generation == self.playback.queue().generation_id()
                        {
                            self.state.awaiting_gapless_key = Some(pending.track_key);
                        } else {
                            self.action_next_track(true, cx);
                        }
                        dirty = true;
                    }
                }
                AudioEvent::StallDetected { track_key, .. } => {
                    if track_key == self.playback.active_track_key()
                        && !self.playback.is_fallback_active()
                        && self.state.fallback_in_flight_key != Some(track_key)
                    {
                        self.trigger_opus_fallback(track_key, cx);
                    }
                }
                AudioEvent::FallbackSpliced { track_key, .. } => {
                    if track_key == self.playback.active_track_key() {
                        self.playback.enter_fallback();
                        self.state.fallback_in_flight_key = None;
                        dirty = true;
                    }
                }
                AudioEvent::DecoderError {
                    track_key, code, ..
                } => {
                    if track_key == self.playback.active_track_key() {
                        self.state.loading_track_key = None;
                        self.state.engine_has_track = false;
                        self.state.pending_toggle = None;
                        let failure = ClientFailure::new(
                            code,
                            RecoveryKind::Internal,
                            "Playback encountered a stream decoding error.",
                        );
                        self.route_failure(&failure, cx);
                        dirty = true;
                    }
                }
            }
        }
        dirty
    }

    fn on_gapless_track_promoted(
        &mut self,
        promoted: Track,
        track_key: u64,
        engine_duration_ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.host.notify_gapless_promoted(track_key);
        self.state.awaiting_gapless_key = None;
        self.state.fallback_in_flight_key = None;
        self.state.toast_recovery = None;
        self.state.elapsed_secs = 0;
        self.state.playback_state = PlaybackState::Playing;

        let art_id = promoted.cover_art_id.clone();
        let _ = self.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
        self.sync_ambient_palette(cx);
        let dur_ms = promoted.duration_ms.max(engine_duration_ms);
        self.sync_clock_labels(0, dur_ms, cx);
        self.load_lyrics_for_track(promoted.id.clone(), track_key, cx);
        self.sync_play_queue_remote(cx);

        let host = Arc::clone(&self.host);
        let track_id = promoted.id;
        cx.spawn(async move |_, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { host.report_now_playing(&track_id, 0) })
                .await;
        })
        .detach();
    }

    fn dispatch_gapless_preload(
        &mut self,
        next_id: TrackId,
        queue_gen: u64,
        cx: &mut Context<Self>,
    ) {
        let active_key = self.playback.active_track_key();
        let next_key = self.playback.allocate_track_key();
        let local_track = self.resolve_track_local(&next_id);
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let result: Fallible<Option<Track>> = cx
                .background_executor()
                .spawn(async move {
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
                })
                .await;
            if let Ok(Some(track)) = result {
                let _ = this.update(cx, |app, _| {
                    if app.playback.active_track_key() == active_key
                        && app.playback.queue().generation_id() == queue_gen
                    {
                        app.playback.set_pending_preload(next_key, queue_gen, track);
                    }
                });
            }
        })
        .detach();
    }

    fn trigger_opus_fallback(&mut self, track_key: u64, cx: &mut Context<Self>) {
        let Some(track) = self.playback.active_track().cloned() else {
            return;
        };
        let target_ms = self.host.clock().position_ms().saturating_add(1_500);
        self.state.fallback_in_flight_key = Some(track_key);

        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.splice_opus_fallback(&track, track_key, target_ms) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.fallback_in_flight_key == Some(track_key) {
                    app.state.fallback_in_flight_key = None;
                }
                if app.playback.active_track_key() != track_key {
                    return;
                }
                if res.is_ok() {
                    app.playback.enter_fallback();
                    let failure = ClientFailure::new(
                        STREAM_FALLBACK,
                        RecoveryKind::StreamFallback,
                        "Connection dipped - switched to Opus 160.",
                    );
                    if let RecoverySurface::Toast(toast) =
                        RecoveryRouter::route(&failure, &RecoveryContext::default())
                    {
                        app.state.toast_recovery = Some(toast);
                    }
                    app.host.logger().emit(
                        Level::Warn,
                        STREAM_FALLBACK_STATE,
                        &[("fallback", true.log_value())],
                    );
                    app.sync_leaf_views(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn submit_scrobble_bg(&self, track_id: TrackId) {
        let host = Arc::clone(&self.host);
        let ts = unix_now_ms();
        let _ = std::thread::Builder::new()
            .name("timbre-scrobble".to_owned())
            .spawn(move || {
                let _ = host.submit_scrobble(&track_id, ts);
            });
    }

    fn sync_playback_state_from_clock(&mut self, clock_state: PlaybackState) -> bool {
        if self.state.loading_track_key == Some(self.playback.active_track_key()) {
            return false;
        }
        if clock_state == PlaybackState::Stopped
            && self.state.engine_has_track
            && self.host.active_output_device().is_none()
        {
            return false;
        }
        if let Some((target, since)) = self.state.pending_toggle {
            if clock_state == target {
                self.state.pending_toggle = None;
            } else if since.elapsed() < Duration::from_millis(600) {
                return false;
            } else {
                self.state.pending_toggle = None;
            }
        }
        if clock_state != self.state.playback_state {
            self.state.playback_state = clock_state;
            return true;
        }
        false
    }
}
