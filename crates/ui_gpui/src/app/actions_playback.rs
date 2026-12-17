//! Playback transport controls, zero-clone source playback, seek, and volume
//! updates. Track/album loading lives in `actions_playback_load.rs`.

use crate::app::TimbreApp;
use gpui::{Context, ScrollStrategy};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use timbre_client_core::{RecoveryAction, StepPrevious, ToastRecovery};
use timbre_client_kernel::{
    ClockSnapshot, PlaybackState, SphereMode, Track, TrackId, Unavailability,
};

const PENDING_SEEK_TTL: Duration = Duration::from_millis(1_500);

/// Identifies a live track list inside `AppViewState` so row/button click
/// handlers avoid cloning full track vectors during `render`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TrackListSource {
    AlbumDetail,
    ArtistTracks,
    Favorites,
    Playlist,
}

impl TimbreApp {
    /// Play a track list sourced directly from current UI state on click.
    pub(crate) fn action_play_source(
        &mut self,
        source: TrackListSource,
        start_index: usize,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) {
        let tracks: Vec<Track> = match source {
            TrackListSource::AlbumDetail => self
                .state
                .selected_album
                .value()
                .map_or_default(|d| d.tracks.items.clone()),
            TrackListSource::ArtistTracks => self
                .state
                .selected_artist
                .value()
                .map_or_default(|(_, trs)| trs.clone()),
            TrackListSource::Favorites => self.state.catalog.favorite_tracks.to_vec(),
            TrackListSource::Playlist => self
                .state
                .selected_playlist
                .value()
                .map_or_default(|(_, trs)| trs.clone()),
        };
        if !tracks.is_empty() {
            self.action_play_tracks(tracks, start_index, shuffle, cx);
        }
    }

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
        let len_u64 = u64::try_from(tracks.len()).unwrap_or(1).max(1);
        let effective_start = if shuffle {
            usize::try_from(seed % len_u64).unwrap_or(0)
        } else {
            start_index.min(tracks.len() - 1)
        };
        if shuffle {
            self.playback.queue_mut().set_shuffle(false, seed);
            self.playback
                .queue_mut()
                .set_queue(ids, Some(effective_start), seed);
            self.playback.queue_mut().set_shuffle(true, seed);
        } else {
            self.playback
                .queue_mut()
                .set_queue(ids, Some(effective_start), seed);
        }
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.state.catalog.queue_tracks = tracks;
        self.state.catalog.cached_queue_rows = None;
        self.queue_scroll.scroll_to_item(0, ScrollStrategy::Top);

        self.state.sources.reset_drm_skip_budget();
        let single_track = self.playback.queue().len() == 1;
        if let Some(active_id) = self.playback.queue().current_track().cloned() {
            self.autoplay_on_new_queue(&active_id, single_track, cx);
            self.play_or_hydrate_track_id(active_id, 0, cx);
        }
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn action_toggle_play(&mut self, cx: &mut Context<Self>) {
        let clock_state = self.host.clock().state();
        let loading = self.state.playback.loading_track_key.is_some();
        if matches!(
            self.state.playback.playback_state,
            PlaybackState::Playing | PlaybackState::Buffering
        ) || matches!(
            clock_state,
            PlaybackState::Playing | PlaybackState::Buffering
        ) {
            self.host.pause();
            self.state.playback.playback_state = PlaybackState::Paused;
            self.state.playback.pending_toggle = Some((PlaybackState::Paused, Instant::now()));
            self.persist_ui_prefs();
        } else if loading {
            self.host.play();
            self.state.playback.playback_state = PlaybackState::Buffering;
            self.state.playback.pending_toggle = None;
        } else if self.state.playback.engine_has_track
            && (clock_state != PlaybackState::Stopped || self.host.active_output_device().is_none())
        {
            self.host.play();
            self.state.playback.playback_state = PlaybackState::Playing;
            self.state.playback.pending_toggle = Some((PlaybackState::Playing, Instant::now()));
        } else {
            let resume_ms = self.state.playback.pending_resume_ms.take().unwrap_or(0);
            if let Some(track) = self.playback.active_track().cloned() {
                self.start_playback_of_track(track, resume_ms, cx);
            } else if let Some(track_id) = self.playback.queue().current_track().cloned() {
                self.play_or_hydrate_track_id(track_id, resume_ms, cx);
            }
            return;
        }
        self.sync_leaf_views(cx);
        cx.notify();
    }

    pub(crate) fn action_next_track(&mut self, auto: bool, cx: &mut Context<Self>) {
        self.state.playback.awaiting_gapless_key = None;
        let outgoing_track = self.playback.active_track().cloned();
        if !auto {
            self.state.sources.reset_drm_skip_budget();
            if let Some(prev) = outgoing_track.as_ref() {
                let pos_ms = self.effective_seek_base_ms();
                self.station_on_manual_next(&prev.id, pos_ms, cx);
                self.autoplay_on_manual_next(&prev.id, pos_ms, prev.duration_ms, cx);
            }
        }
        let Some(next_id) = self.playback.advance_next(auto) else {
            let last_id = outgoing_track.map(|t| t.id);
            let _ = self.host.stop();
            self.host.set_stopped_clock(0, 0);
            self.playback.clear_active_track();
            self.clear_lyrics_leaves(0, cx);
            self.state.playback.loading_track_key = None;
            self.state.playback.engine_has_track = false;
            self.state.playback.pending_toggle = None;
            self.state.playback.pending_seek = None;
            self.state.playback.elapsed_secs = 0;
            self.state.playback.playback_state = PlaybackState::Stopped;
            self.scrubber
                .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
            self.sync_clock_labels(0, 0, cx);
            self.persist_ui_prefs();
            self.sync_leaf_views(cx);
            if auto {
                self.autoplay_try_continue_at_end(last_id, cx);
            }
            cx.notify();
            return;
        };
        if auto
            && self.state.sources.track_availability(&next_id)
                == Some(Unavailability::DrmUnsupported)
        {
            self.state.show_toast(ToastRecovery {
                sphere_mode: SphereMode::Locked,
                title: "DRM track skipped".to_owned(),
                detail: "Tracks requiring client-side DRM cannot play in this player.".to_owned(),
                actions: vec![RecoveryAction::Dismiss],
            });
            if self
                .state
                .sources
                .consume_drm_skip(self.playback.queue().len())
            {
                self.action_next_track(true, cx);
                return;
            }
            let _ = self.host.stop();
            self.state.playback.engine_has_track = false;
            self.state.playback.playback_state = PlaybackState::Stopped;
            self.sync_leaf_views(cx);
            cx.notify();
            return;
        }
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.play_or_hydrate_track_id_mode(next_id, 0, auto, cx);
        self.sync_play_queue_remote(cx);
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn action_prev_track(&mut self, cx: &mut Context<Self>) {
        self.state.playback.awaiting_gapless_key = None;
        let pos_ms = self.effective_seek_base_ms();
        match self.playback.step_previous(pos_ms) {
            StepPrevious::Empty => {}
            StepPrevious::RestartTrack(_) => {
                self.host
                    .set_queue_generation(self.playback.queue().generation_id());
                self.action_seek_ms(0, cx);
            }
            StepPrevious::Changed(prev_id) => {
                self.state.sources.reset_drm_skip_budget();
                self.host
                    .set_queue_generation(self.playback.queue().generation_id());
                self.play_or_hydrate_track_id(prev_id, 0, cx);
                self.sync_play_queue_remote(cx);
                self.persist_ui_prefs();
            }
        }
        cx.notify();
    }

    pub(crate) fn action_toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        let next = !self.playback.queue().is_shuffled();
        self.playback
            .queue_mut()
            .set_shuffle(next, unix_now_ms().max(1));
        self.commit_queue_order_change(cx);
    }

    pub(crate) fn action_cycle_repeat(&mut self, cx: &mut Context<Self>) {
        let next = self.playback.queue().repeat_mode().cycle();
        self.playback.queue_mut().set_repeat_mode(next);
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }

    pub(crate) fn effective_seek_base_ms(&self) -> u64 {
        let snap = self.host.clock().snapshot();
        if let Some((target_ms, base_gen, since)) = self.state.playback.pending_seek
            && snap.generation_id == base_gen
            && since.elapsed() < PENDING_SEEK_TTL
        {
            return target_ms;
        }
        self.state
            .playback
            .pending_resume_ms
            .unwrap_or(snap.position_ms)
    }

    pub(crate) fn action_seek_ms(&mut self, target_ms: u64, cx: &mut Context<Self>) {
        if self.playback.active_track().is_none() {
            return;
        }
        let dur_ms = self.active_duration_ms();
        let clamped_ms = if dur_ms > 250 {
            target_ms.min(dur_ms.saturating_sub(250))
        } else if dur_ms > 0 {
            target_ms.min(dur_ms.saturating_sub(1))
        } else {
            0
        };
        let snap = self.host.clock().snapshot();
        self.playback.notify_seek(clamped_ms);
        if snap.state == PlaybackState::Stopped || !self.state.playback.engine_has_track {
            self.state.playback.pending_resume_ms = Some(clamped_ms);
            self.state.playback.pending_seek = None;
            self.scrubber
                .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
            self.host.set_stopped_clock(dur_ms, clamped_ms);
        } else {
            self.state.playback.pending_seek =
                Some((clamped_ms, snap.generation_id, Instant::now()));
            self.scrubber
                .update(cx, |v, cx| v.set_pending_position_ms(Some(clamped_ms), cx));
            let seek_seq = self.host.claim_seek();
            let track_key = self.playback.active_track_key();
            self.spawn_scoped(
                move |host| host.seek_ms_claimed(clamped_ms, seek_seq),
                move |app, res, cx| {
                    if let Err(err) = res
                        && app.playback.active_track_key() == track_key
                    {
                        app.state.playback.pending_seek = None;
                        app.scrubber
                            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
                        app.route_failure(&err, cx);
                    }
                },
                cx,
            );
        }
        self.state.playback.elapsed_secs = clamped_ms / 1_000;
        self.sync_clock_labels(self.state.playback.elapsed_secs, dur_ms, cx);
        self.drawer_lyrics.update(cx, |_, cx| cx.notify());
        self.expand_lyrics.update(cx, |_, cx| cx.notify());
        self.scrubber.update(cx, |_, cx| cx.notify());
        self.host.notify_media_seeked(clamped_ms);
        self.persist_ui_prefs();
    }

    pub(crate) fn action_preview_volume(&mut self, volume: f32) {
        let clamped = self.playback.set_volume(volume);
        self.host.set_volume(clamped);
        self.sync_mpris_state();
    }

    pub(crate) fn on_active_track_started(
        &mut self,
        duration_ms: u64,
        snap: ClockSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.state.playback.loading_track_key = None;
        self.state.playback.engine_has_track = true;
        if self.state.playback.playback_state == PlaybackState::Paused {
            // Every committed load starts the engine; a pause pressed while
            // buffering is replayed here before the clock reports Playing.
            self.host.pause();
            self.state.playback.pending_toggle = Some((PlaybackState::Paused, Instant::now()));
        } else {
            self.state.playback.playback_state = snap.state;
        }
        let duration = self.active_duration_ms().max(duration_ms);
        self.sync_clock_labels(self.state.playback.elapsed_secs, duration, cx);
    }

    pub(crate) fn action_toggle_mute(&mut self, volume: f32, cx: &mut Context<Self>) {
        if volume <= 0.01 {
            // Muted since startup has nothing to return to; fall back to the session default.
            let restore = self.state.playback.pre_mute_volume.take().unwrap_or(0.85);
            self.action_set_volume(restore, cx);
        } else {
            self.state.playback.pre_mute_volume = Some(volume);
            self.action_set_volume(0.0, cx);
        }
    }

    pub(crate) fn action_set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        let clamped = self.playback.set_volume(volume);
        self.host.set_volume(clamped);
        let bar_theme = if self.state.expand_bar_dark {
            self.expand_theme_and_palette(cx).0
        } else {
            self.state.theme
        };
        self.volume_slider
            .update(cx, |v, cx| v.set_state(clamped, bar_theme, cx));
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }
}

pub(crate) fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
