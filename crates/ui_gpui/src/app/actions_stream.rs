//! Track lyrics loading/clearing, Opus 160 stall fallback splicing, and
//! background scrobble submission.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use crate::failures::STREAM_FALLBACK;
use crate::log_events::STREAM_FALLBACK_STATE;
use crate::views::empty_lyrics_engine;
use gpui::Context;
use std::sync::Arc;
use timbre_client_core::{LyricsEngine, RecoveryContext, RecoveryRouter, RecoverySurface};
use timbre_client_kernel::{ClientFailure, Level, LogValue, RecoveryKind, TrackId};

impl TimbreApp {
    /// Synchronously clear drawer and Expand lyrics leaves so a previous track's
    /// lines never linger while a new track loads or after clearing the queue.
    pub(crate) fn clear_lyrics_leaves(&mut self, track_key: u64, cx: &mut Context<Self>) {
        self.state.playback.has_lyrics = false;
        let empty = empty_lyrics_engine();
        self.drawer_lyrics
            .update(cx, |v, cx| v.set_lyrics(track_key, Arc::clone(&empty), cx));
        self.expand_lyrics
            .update(cx, |v, cx| v.set_lyrics(track_key, empty, cx));
    }

    pub(crate) fn load_lyrics_for_track(
        &self,
        track_id: TrackId,
        track_key: u64,
        cx: &mut Context<Self>,
    ) {
        self.spawn_scoped(
            move |host| host.track_lyrics(&track_id).unwrap_or_default(),
            move |app, tracks, cx| {
                if app.playback.active_track_key() != track_key {
                    return;
                }
                let chosen = tracks
                    .iter()
                    .find(|t| t.synced && !t.lines.is_empty())
                    .or_else(|| tracks.iter().find(|t| !t.lines.is_empty()))
                    .cloned();
                app.state.playback.has_lyrics = chosen.is_some();
                let engine =
                    chosen.map_or_else(empty_lyrics_engine, |tr| Arc::new(LyricsEngine::new(tr)));
                app.drawer_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, Arc::clone(&engine), cx));
                app.expand_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, engine, cx));
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn trigger_opus_fallback(&mut self, track_key: u64, cx: &mut Context<Self>) {
        let Some(track) = self.playback.active_track().cloned() else {
            return;
        };
        let target_ms = if let Some((seek_ms, _, _)) = self.state.playback.pending_seek {
            seek_ms
        } else if self.state.playback.loading_track_key == Some(track_key) {
            self.state.playback.pending_resume_ms.unwrap_or(0)
        } else {
            self.host.clock().position_ms().saturating_add(1_500)
        };
        self.state.playback.fallback_in_flight_key = Some(track_key);

        self.spawn_scoped(
            move |host| host.splice_opus_fallback(&track, track_key, target_ms),
            move |app, res, cx| {
                if app.state.playback.fallback_in_flight_key == Some(track_key) {
                    app.state.playback.fallback_in_flight_key = None;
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
                        app.state.show_toast(toast);
                    }
                    app.host.logger().emit(
                        Level::Warn,
                        STREAM_FALLBACK_STATE,
                        &[("fallback", true.log_value())],
                    );
                    app.sync_leaf_views(cx);
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(crate) fn submit_scrobble_bg(&self, track_id: TrackId, cx: &Context<Self>) {
        let host = Arc::clone(&self.host);
        let ts = unix_now_ms();
        cx.background_executor()
            .spawn(async move {
                let _ = host.submit_scrobble(&track_id, ts);
            })
            .detach();
    }
}
