//! Track lyrics loading/clearing, Opus 160 stall fallback splicing, and
//! background scrobble submission.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use crate::app::art_tracker::ArtRetryTimer;
use crate::app::expand_sheet::ExpandSheetView;
use crate::failures::STREAM_FALLBACK;
use crate::log_events::STREAM_FALLBACK_STATE;
use crate::scale::px;
use crate::views::{empty_lyrics_engine, pick_lyrics_track};
use gpui::{Context, ScrollStrategy, Window, point};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;
use timbre_client_core::{
    LyricsEngine, RecoveryContext, RecoveryRouter, RecoverySurface, clamp_lyrics_offset_ms,
};
use timbre_client_kernel::{ClientFailure, Level, LogValue, RecoveryKind, TrackId};

/// Latest-wins serialized writer for per-track lyrics sync offset updates so
/// rapid `+/-0.25s` clicks never persist out of order and never block the UI thread.
#[derive(Clone, Default)]
pub(crate) struct LyricsOffsetSaver {
    pending: Arc<Mutex<HashMap<TrackId, i32>>>,
    write_gate: Arc<Mutex<()>>,
}

impl LyricsOffsetSaver {
    pub(crate) fn enqueue(&self, track_id: TrackId, offset_ms: i32) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(track_id, offset_ms);
    }

    pub(crate) fn pending_for(&self, track_id: &TrackId) -> Option<i32> {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(track_id)
            .copied()
    }

    pub(crate) fn flush_track(&self, host: &dyn crate::host::AppHost, track_id: &TrackId) {
        let _gate = self
            .write_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let next = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(track_id);
        if let Some(offset_ms) = next {
            let _ = host.set_lyrics_offset_ms(track_id, offset_ms);
        }
    }

    pub(crate) fn clear(&self) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

impl TimbreApp {
    /// Synchronously clear drawer and Expand lyrics leaves so a previous track's
    /// lines never linger while a new track loads or after clearing the queue.
    pub(crate) fn clear_lyrics_leaves(&mut self, track_key: u64, cx: &mut Context<Self>) {
        self.state.playback.has_lyrics = false;
        self.state.playback.lyrics_offset_ms = 0;
        let empty = empty_lyrics_engine();
        self.drawer_lyrics.update(cx, |v, cx| {
            v.set_offset_ms(0, cx);
            v.set_lyrics(track_key, Arc::clone(&empty), cx);
        });
        self.expand_lyrics.update(cx, |v, cx| {
            v.set_offset_ms(0, cx);
            v.set_lyrics(track_key, empty, cx);
        });
    }

    /// Update and persist the synced lyrics timing offset for the active track
    /// without rebuilding cached workspace panes.
    pub(crate) fn action_set_lyrics_offset(&mut self, offset_ms: i32, cx: &mut Context<Self>) {
        let clamped = clamp_lyrics_offset_ms(offset_ms);
        self.state.playback.lyrics_offset_ms = clamped;
        self.drawer_lyrics
            .update(cx, |v, cx| v.set_offset_ms(clamped, cx));
        self.expand_lyrics
            .update(cx, |v, cx| v.set_offset_ms(clamped, cx));
        let Some(track_id) = self.playback.active_track().map(|t| t.id.clone()) else {
            return;
        };
        let saver = self.lyrics_offset_saves.clone();
        saver.enqueue(track_id.clone(), clamped);
        let host = Arc::clone(&self.host);
        cx.background_executor()
            .spawn(async move {
                saver.flush_track(host.as_ref(), &track_id);
            })
            .detach();
    }

    pub(crate) fn load_lyrics_for_track(
        &self,
        track_id: TrackId,
        track_key: u64,
        cx: &mut Context<Self>,
    ) {
        // Always query the server even when the origin provider omits lyrics:
        // the server's LyricsEnricher checks cross-providers, LRCLIB, and NetEase.
        let saver = self.lyrics_offset_saves.clone();
        self.spawn_scoped(
            move |host| {
                let tracks = host.track_lyrics(&track_id).unwrap_or_default();
                let offset_ms = saver
                    .pending_for(&track_id)
                    .unwrap_or_else(|| host.lyrics_offset_ms(&track_id).unwrap_or(0));
                (tracks, clamp_lyrics_offset_ms(offset_ms))
            },
            move |app, (tracks, offset_ms), cx| {
                if app.playback.active_track_key() != track_key {
                    return;
                }
                let chosen = pick_lyrics_track(&tracks);
                let arrived = chosen.is_some();
                let synced = chosen.as_ref().is_some_and(|t| t.synced);
                let applied_offset = if synced { offset_ms } else { 0 };
                app.state.playback.has_lyrics = arrived;
                app.state.playback.lyrics_offset_ms = applied_offset;
                let engine =
                    chosen.map_or_else(empty_lyrics_engine, |tr| Arc::new(LyricsEngine::new(tr)));
                app.drawer_lyrics.update(cx, |v, cx| {
                    v.set_offset_ms(applied_offset, cx);
                    v.set_lyrics(track_key, Arc::clone(&engine), cx);
                });
                app.expand_lyrics.update(cx, |v, cx| {
                    v.set_offset_ms(applied_offset, cx);
                    v.set_lyrics(track_key, engine, cx);
                });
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
        let Some(track) = self
            .playback
            .active_track()
            .filter(|t| can_opus_fallback(t))
            .cloned()
        else {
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
        self.lyrics_offset_saves.clear();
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
            &self.remote_collection_scroll,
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
            &self.remote_scroll,
            &self.favorites_scroll,
            &self.playlists_list_scroll,
            &self.settings_devices_scroll,
        ] {
            handle.set_offset(zero);
        }
        self.art_retry = ArtRetryTimer::default();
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

/// Only local lossless (or unknown-codec local) streams benefit from switching
/// to a transcoded Opus 160 fallback on slow links. Remote provider tracks are
/// already streamed directly as provider audio and simply buffer on start.
pub(crate) fn can_opus_fallback(track: &timbre_client_kernel::Track) -> bool {
    if track.id.is_remote() {
        return false;
    }
    let lossy = |s: &str| {
        matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "opus" | "vorbis" | "ogg" | "mp3" | "aac" | "m4a" | "mp4a" | "wma"
        )
    };
    if track.codec.as_deref().is_some_and(lossy) {
        return false;
    }
    if track.codec.is_none() && lossy(&track.suffix) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::can_opus_fallback;
    use timbre_client_kernel::{AlbumId, ReplayGain, Track, TrackId};

    fn sample_track(id: &str, codec: Option<&str>, suffix: &str) -> Track {
        Track {
            id: TrackId::new(id).unwrap(),
            title: "Track".to_owned(),
            sort_name: None,
            album_id: AlbumId::new("al").unwrap(),
            album: "Album".to_owned(),
            display_artist: "Artist".to_owned(),
            display_album_artist: "Artist".to_owned(),
            display_composer: String::new(),
            credits: Vec::new(),
            track_number: None,
            disc_number: None,
            year: None,
            genres: Vec::new(),
            musicbrainz_id: None,
            isrc: Vec::new(),
            moods: Vec::new(),
            bpm: None,
            comment: None,
            media_type: None,
            explicit_status: None,
            movements: Vec::new(),
            groupings: Vec::new(),
            works: Vec::new(),
            show_movement: None,
            replay_gain: ReplayGain::default(),
            cover_art_id: None,
            duration_ms: 180_000,
            size: 0,
            bitrate_kbps: None,
            sample_rate: None,
            channels: None,
            bit_depth: None,
            suffix: suffix.to_owned(),
            container: None,
            codec: codec.map(str::to_owned),
            validator: None,
            created_at_ms: 0,
        }
    }

    #[test]
    fn opus_fallback_skips_remote_and_lossy_tracks() {
        assert!(!can_opus_fallback(&sample_track("ytm~t.abc", None, "")));
        assert!(!can_opus_fallback(&sample_track(
            "soundcloud~t.123",
            Some("flac"),
            "flac"
        )));
        assert!(!can_opus_fallback(&sample_track(
            "spotify~t.xyz",
            Some("vorbis"),
            "ogg"
        )));
        assert!(!can_opus_fallback(&sample_track(
            "101",
            Some("opus"),
            "opus"
        )));
        assert!(!can_opus_fallback(&sample_track("102", Some("mp3"), "mp3")));
        assert!(!can_opus_fallback(&sample_track("103", None, "m4a")));
        assert!(can_opus_fallback(&sample_track(
            "201",
            Some("flac"),
            "flac"
        )));
        assert!(can_opus_fallback(&sample_track("202", Some("alac"), "m4a")));
        assert!(can_opus_fallback(&sample_track("203", None, "")));
    }
}
