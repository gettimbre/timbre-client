//! OS media controls (Linux MPRIS2) snapshot publishing and inbound command dispatch.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use gpui::{Context, Window};
use timbre_client_core::RepeatMode;
use timbre_client_kernel::PlaybackState;
use timbre_edge_mpris::{
    MprisCommand, MprisLoopStatus, MprisPlaybackStatus, MprisState, MprisTrack, SeekAction,
    build_track_object_path, compute_seek_target, ms_to_us,
};

impl TimbreApp {
    /// Start the event-driven consumer draining inbound OS media control commands.
    pub(crate) fn start_media_controls_loop(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(queue) = self.host.media_command_queue() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            while let Some(command) = queue.next().await {
                let alive = this.update_in(cx, |app, window, cx| {
                    app.handle_media_command(command, window, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Push the current playback snapshot to the host media-controls bridge.
    pub(crate) fn sync_mpris_state(&self) {
        self.host.publish_media_state(self.build_mpris_state());
    }

    /// Build the authoritative MPRIS2 snapshot from live `TimbreApp` state.
    pub(crate) fn build_mpris_state(&self) -> MprisState {
        let connected = self.state.connection.connected_server.is_some();
        let queue = self.playback.queue();
        let loop_status = match queue.repeat_mode() {
            RepeatMode::Off => MprisLoopStatus::None,
            RepeatMode::One => MprisLoopStatus::Track,
            RepeatMode::All => MprisLoopStatus::Playlist,
        };
        if !connected {
            return MprisState {
                status: MprisPlaybackStatus::Stopped,
                track: None,
                volume: self.playback.volume(),
                loop_status,
                shuffle: queue.is_shuffled(),
                can_go_next: false,
                can_go_previous: false,
                can_play: false,
                can_pause: false,
                can_seek: false,
            };
        }

        let active = self.playback.active_track();
        let duration_ms = self.active_duration_ms();
        let status = if active.is_none() {
            MprisPlaybackStatus::Stopped
        } else {
            match self.state.playback.playback_state {
                PlaybackState::Playing | PlaybackState::Buffering => MprisPlaybackStatus::Playing,
                PlaybackState::Paused => MprisPlaybackStatus::Paused,
                PlaybackState::Stopped => MprisPlaybackStatus::Stopped,
            }
        };
        let track = active.map(|tr| {
            let artists = if tr.display_artist.trim().is_empty() {
                tr.credits
                    .iter()
                    .filter(|c| c.role == "artist" && !c.artist_name.trim().is_empty())
                    .map(|c| c.artist_name.clone())
                    .collect()
            } else {
                vec![tr.display_artist.clone()]
            };
            let album_artists = if tr.display_album_artist.trim().is_empty() {
                Vec::new()
            } else {
                vec![tr.display_album_artist.clone()]
            };
            MprisTrack {
                track_key: self.playback.active_track_key(),
                track_id: tr.id.as_str().to_owned(),
                title: tr.title.clone(),
                artists,
                album: tr.album.clone(),
                album_artists,
                genres: tr.genres.clone(),
                track_number: tr.track_number,
                disc_number: tr.disc_number,
                duration_ms,
                cover_art_id: tr.cover_art_id.clone(),
                art_url: None,
            }
        });
        let can_go_next = !queue.is_empty()
            && match queue.current_index() {
                Some(cur) => cur + 1 < queue.len() || queue.repeat_mode() == RepeatMode::All,
                None => true,
            };
        let has_track = active.is_some();
        MprisState {
            status,
            track,
            volume: self.playback.volume(),
            loop_status,
            shuffle: queue.is_shuffled(),
            can_go_next,
            can_go_previous: has_track || queue.current_index().is_some(),
            can_play: has_track || !queue.is_empty(),
            can_pause: has_track,
            can_seek: has_track && duration_ms > 0,
        }
    }

    /// Execute one inbound OS media control command on the GPUI main thread.
    pub(crate) fn handle_media_command(
        &mut self,
        command: MprisCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            MprisCommand::Raise => {
                window.activate_window();
                cx.activate(true);
                return;
            }
            MprisCommand::Quit => {
                self.persist_ui_prefs_sync();
                cx.quit();
                return;
            }
            _ => {}
        }

        if self.state.connection.connected_server.is_none() {
            return;
        }

        match command {
            MprisCommand::Play => self.action_play(cx),
            MprisCommand::Pause => self.action_pause(cx),
            MprisCommand::PlayPause => self.action_toggle_play(cx),
            MprisCommand::Stop => self.action_stop(cx),
            MprisCommand::Next => self.action_next_track(false, cx),
            MprisCommand::Previous => self.action_prev_track(cx),
            MprisCommand::Seek { offset_us } => self.action_media_seek_relative(offset_us, cx),
            MprisCommand::SetPosition {
                track_path,
                position_us,
            } => self.action_media_set_position(&track_path, position_us, cx),
            MprisCommand::SetVolume(volume) => self.action_set_volume(volume, cx),
            MprisCommand::SetShuffle(enabled) => self.action_set_shuffle(enabled, cx),
            MprisCommand::SetLoopStatus(status) => self.action_set_repeat_from_mpris(status, cx),
            MprisCommand::Raise | MprisCommand::Quit => {}
        }
    }

    fn is_playing_or_buffering(&self) -> bool {
        let clock_state = self.host.clock().state();
        matches!(
            self.state.playback.playback_state,
            PlaybackState::Playing | PlaybackState::Buffering
        ) || matches!(
            clock_state,
            PlaybackState::Playing | PlaybackState::Buffering
        )
    }

    fn action_play(&mut self, cx: &mut Context<Self>) {
        if self.is_playing_or_buffering() {
            return;
        }
        self.action_toggle_play(cx);
    }

    fn action_pause(&mut self, cx: &mut Context<Self>) {
        if !self.is_playing_or_buffering() {
            return;
        }
        self.action_toggle_play(cx);
    }

    fn action_stop(&mut self, cx: &mut Context<Self>) {
        let dur_ms = self.active_duration_ms();
        let _ = self.host.stop();
        self.host.set_stopped_clock(dur_ms, 0);
        self.state.playback.loading_track_key = None;
        self.state.playback.engine_has_track = false;
        self.state.playback.pending_toggle = None;
        self.state.playback.pending_seek = None;
        self.state.playback.pending_resume_ms = None;
        self.state.playback.awaiting_gapless_key = None;
        self.state.playback.fallback_in_flight_key = None;
        self.state.playback.elapsed_secs = 0;
        self.state.playback.playback_state = PlaybackState::Stopped;
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
        self.sync_clock_labels(0, dur_ms, cx);
        self.persist_ui_prefs();
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn action_media_seek_relative(&mut self, offset_us: i64, cx: &mut Context<Self>) {
        if self.playback.active_track().is_none() {
            return;
        }
        match compute_seek_target(
            self.effective_seek_base_ms(),
            self.active_duration_ms(),
            offset_us,
        ) {
            SeekAction::Ignore => {}
            SeekAction::SeekTo(target_ms) => self.action_seek_ms(target_ms, cx),
            SeekAction::AdvanceNext => self.action_next_track(false, cx),
        }
    }

    fn action_media_set_position(
        &mut self,
        track_path: &str,
        position_us: i64,
        cx: &mut Context<Self>,
    ) {
        if position_us < 0 {
            return;
        }
        let Some(track) = self.playback.active_track() else {
            return;
        };
        let expected = build_track_object_path(self.playback.active_track_key(), track.id.as_str());
        if track_path != expected {
            return;
        }
        let dur_ms = self.active_duration_ms();
        if dur_ms == 0 || position_us > ms_to_us(dur_ms) {
            return;
        }
        let target_ms = u64::try_from(position_us / 1_000).unwrap_or(0);
        self.action_seek_ms(target_ms, cx);
    }

    fn action_set_shuffle(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.playback.queue().is_shuffled() == enabled {
            self.sync_mpris_state();
            return;
        }
        self.playback
            .queue_mut()
            .set_shuffle(enabled, unix_now_ms().max(1));
        self.commit_queue_order_change(cx);
    }

    fn action_set_repeat_from_mpris(&mut self, status: MprisLoopStatus, cx: &mut Context<Self>) {
        let mode = match status {
            MprisLoopStatus::None => RepeatMode::Off,
            MprisLoopStatus::Track => RepeatMode::One,
            MprisLoopStatus::Playlist => RepeatMode::All,
        };
        if self.playback.queue().repeat_mode() == mode {
            self.sync_mpris_state();
            return;
        }
        self.playback.queue_mut().set_repeat_mode(mode);
        self.playback.clear_pending_preload();
        self.host
            .set_queue_generation(self.playback.queue().generation_id());
        self.persist_ui_prefs();
        self.sync_mpris_state();
        cx.notify();
    }
}
