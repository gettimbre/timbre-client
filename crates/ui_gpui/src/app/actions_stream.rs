//! Track lyrics loading/clearing, Opus 160 stall fallback splicing, and
//! background scrobble submission.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use crate::app::expand_sheet::ExpandSheetView;
use crate::failures::STREAM_FALLBACK;
use crate::log_events::STREAM_FALLBACK_STATE;
use crate::scale::px;
use crate::views::{empty_lyrics_engine, pick_lyrics_track};
use gpui::{Context, ScrollStrategy, Window, point};
use std::sync::Arc;
use std::time::Instant;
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
        if self.state.sources.lyrics_known_absent(track_id.as_str()) {
            return;
        }
        self.spawn_scoped(
            move |host| host.track_lyrics(&track_id).unwrap_or_default(),
            move |app, tracks, cx| {
                if app.playback.active_track_key() != track_key {
                    return;
                }
                let chosen = pick_lyrics_track(&tracks);
                app.state.playback.has_lyrics = chosen.is_some();
                let arrived = chosen.is_some();
                let engine =
                    chosen.map_or_else(empty_lyrics_engine, |tr| Arc::new(LyricsEngine::new(tr)));
                app.drawer_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, Arc::clone(&engine), cx));
                app.expand_lyrics
                    .update(cx, |v, cx| v.set_lyrics(track_key, engine, cx));
                if arrived {
                    // Remote lyrics land well after the track starts; fade them in.
                    let now = Instant::now();
                    app.drawer_lyrics.update(cx, |v, cx| v.begin_intro(now, cx));
                    app.expand_lyrics.update(cx, |v, cx| v.begin_intro(now, cx));
                }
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

    /// Clear all server-scoped playback, queue, lyrics, art cache, and catalog
    /// state while advancing `session_epoch`. Used by sign-out, explicit server
    /// switch, and onboarding reconnect onto a different server profile.
    pub(crate) fn teardown_server_state(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.host.stop();
        self.host.set_stopped_clock(0, 0);
        self.playback.queue_mut().set_queue(Vec::new(), None, 1);
        self.playback.clear_active_track();
        self.clear_lyrics_leaves(0, cx);
        self.state.reset_server_data();
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
        self.sync_clock_labels(0, 0, cx);
        self.credential_input.update(cx, |input, cx| {
            input.set_value("", cx);
            input.configure("Device key (tbk_...)", true, cx);
        });
        self.search_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.new_playlist_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.provider_link_input
            .update(cx, |input, cx| input.set_value("", cx));
        for handle in [
            &self.album_grid_scroll,
            &self.artists_scroll,
            &self.tracks_scroll,
            &self.playlist_scroll,
            &self.folders_scroll,
            &self.queue_scroll,
        ] {
            handle.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.smooth_scrolls.cancel_all();
        let zero = point(px(0.0), px(0.0));
        for handle in [
            &self.album_detail_scroll,
            &self.artist_detail_scroll,
            &self.search_scroll,
            &self.sources_scroll,
            &self.favorites_scroll,
            &self.playlists_list_scroll,
            &self.settings_devices_scroll,
        ] {
            handle.set_offset(zero);
        }
        self.art_cache.update(cx, |cache, cx| {
            cache.clear_and_drop_in(window.as_deref_mut(), cx);
        });
        if let Some(win) = window {
            self.focus.focus(win, cx);
        }
        self.expand_sheet.update(cx, ExpandSheetView::snap_closed);
        self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        self.sync_sidebar_rail(Instant::now(), cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Full local teardown from a window callback (sign-out or switch server).
    pub(crate) fn teardown_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.teardown_server_state(Some(window), cx);
    }
}
