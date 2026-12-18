//! Headless playback session controller coordinating [`QueueEngine`], active
//! track metadata, scrobble thresholds, T-15s gapless lookahead, and fallback state.

mod resilience;
mod scrobble;
mod session;

pub use resilience::{
    AUTO_SKIP_DELAY_MS, FailureStage, HEALTHY_PLAYBACK_MS, MAX_AUTO_SKIPS, MAX_RECONNECTS,
    PlaybackResilience, ResilienceStep, START_RETRY_DELAY_MS,
};
pub use scrobble::{
    SCROBBLE_MAX_MS, SCROBBLE_MIN_MS, SCROBBLE_SHORT_PERCENT, ScrobbleTracker,
    mid_track_scrobble_threshold_ms,
};
pub use session::{RightTab, SessionState};

use crate::queue::{QueueEngine, RepeatMode, StepPrevious};
use timbre_client_kernel::{ReplayGainMode, ServerId, ThemeMode, Track, TrackId};

/// Gapless lookahead window before track end (`15 s`).
pub const PRELOAD_LOOKAHEAD_MS: u64 = 15_000;

/// Metadata for the track currently preloaded in the audio engine for 0-sample
/// gapless transition.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPreload {
    /// Monotonic track key assigned to the preloaded track.
    pub track_key: u64,
    /// Queue generation token when the preload was dispatched.
    pub queue_generation: u64,
    /// Full track metadata to promote seamlessly on `TrackStarted`.
    pub track: Track,
}

/// Pure playback orchestration session coordinating [`QueueEngine`], active
/// track metadata, scrobble thresholds, T-15s gapless lookahead deduplication,
/// Opus fallback state, and persisted [`SessionState`] snapshots.
#[derive(Clone, Debug)]
pub struct PlaybackSession {
    queue: QueueEngine,
    active_track: Option<Track>,
    volume: f32,
    replay_gain: ReplayGainMode,
    fallback_active: bool,
    preload_sent_for: Option<(u64, TrackId)>,
    pending_preload: Option<PendingPreload>,
    scrobble: ScrobbleTracker,
    next_track_key: u64,
    active_track_key: u64,
}

impl Default for PlaybackSession {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackSession {
    /// Construct a fresh playback session with default volume (`0.85`) and `Track` ReplayGain.
    pub fn new() -> Self {
        Self {
            queue: QueueEngine::new(),
            active_track: None,
            volume: 0.85,
            replay_gain: ReplayGainMode::Track,
            fallback_active: false,
            preload_sent_for: None,
            pending_preload: None,
            scrobble: ScrobbleTracker::new(),
            next_track_key: 1,
            active_track_key: 0,
        }
    }

    /// Borrow the underlying [`QueueEngine`].
    pub const fn queue(&self) -> &QueueEngine {
        &self.queue
    }

    /// Mutably borrow the underlying [`QueueEngine`].
    pub fn queue_mut(&mut self) -> &mut QueueEngine {
        &mut self.queue
    }

    /// Active track metadata, when loaded.
    pub const fn active_track(&self) -> Option<&Track> {
        self.active_track.as_ref()
    }

    /// Opaque monotonic track key identifying the current playback instance.
    pub const fn active_track_key(&self) -> u64 {
        self.active_track_key
    }

    /// Allocate a fresh monotonic track key for a load or gapless preload.
    pub fn allocate_track_key(&mut self) -> u64 {
        let key = self.next_track_key;
        self.next_track_key = self.next_track_key.saturating_add(1).max(1);
        key
    }

    /// Record that `track` became active at `start_offset_ms`, clearing any prior
    /// fallback flag and resetting scrobble tracking.
    pub fn set_active_track(&mut self, track: Track, track_key: u64, start_offset_ms: u64) {
        self.scrobble
            .reset_for_track(track.id.clone(), track.duration_ms, start_offset_ms);
        self.active_track = Some(track);
        self.active_track_key = track_key;
        self.fallback_active = false;
        self.preload_sent_for = None;
        self.pending_preload = None;
    }

    /// Give the active track a new key after its stream was reopened. Unlike
    /// [`Self::set_active_track`] the time already played keeps counting.
    pub fn rekey_active_track(&mut self, track_key: u64, position_ms: u64) {
        self.active_track_key = track_key;
        self.fallback_active = false;
        self.preload_sent_for = None;
        self.pending_preload = None;
        self.scrobble.on_seek(position_ms);
    }

    /// Clear active track state when playback stops.
    pub fn clear_active_track(&mut self) {
        self.active_track = None;
        self.active_track_key = 0;
        self.fallback_active = false;
        self.preload_sent_for = None;
        self.pending_preload = None;
        self.scrobble.clear();
    }

    /// Record a successfully dispatched gapless preload for `track_key`.
    pub fn set_pending_preload(&mut self, track_key: u64, queue_generation: u64, track: Track) {
        self.pending_preload = Some(PendingPreload {
            track_key,
            queue_generation,
            track,
        });
    }

    /// Inspect the currently pending gapless preload, if any.
    pub const fn pending_preload(&self) -> Option<&PendingPreload> {
        self.pending_preload.as_ref()
    }

    /// Returns `true` when `track_key` matches the currently pending gapless preload.
    pub fn is_pending_preload(&self, track_key: u64) -> bool {
        self.pending_preload
            .as_ref()
            .is_some_and(|p| p.track_key == track_key)
    }

    /// Clear any pending gapless preload (for example after a queue mutation).
    pub fn clear_pending_preload(&mut self) {
        self.pending_preload = None;
    }

    /// Promote a gaplessly transitioned preloaded track when the audio engine
    /// emits `TrackStarted { track_key }` matching [`Self::pending_preload`].
    ///
    /// Advances the queue pointer without reloading the audio engine, resets
    /// scrobble tracking for Track B, clears fallback state, and re-arms T-15s
    /// preload lookahead for the track after Track B.
    pub fn promote_preloaded_track(&mut self, track_key: u64) -> Option<Track> {
        let pending = self.pending_preload.as_ref()?;
        if pending.track_key != track_key {
            return None;
        }
        let pending = self.pending_preload.take()?;
        if self.queue.generation_id() == pending.queue_generation
            || self.peek_next_auto().as_ref() == Some(&pending.track.id)
        {
            let _ = self.queue.advance_next(true);
        }
        self.set_active_track(pending.track.clone(), track_key, 0);
        Some(pending.track)
    }

    /// Current linear UI volume in `0.0..=1.0`.
    pub const fn volume(&self) -> f32 {
        self.volume
    }

    /// Update linear UI volume clamped to `0.0..=1.0`.
    pub fn set_volume(&mut self, volume: f32) -> f32 {
        self.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            self.volume
        };
        self.volume
    }

    /// Active ReplayGain mode.
    pub const fn replay_gain(&self) -> ReplayGainMode {
        self.replay_gain
    }

    /// Update ReplayGain mode.
    pub fn set_replay_gain(&mut self, mode: ReplayGainMode) {
        self.replay_gain = mode;
    }

    /// Whether the active stream is currently playing `Opus 160` stall fallback.
    pub const fn is_fallback_active(&self) -> bool {
        self.fallback_active
    }

    /// Mark that playback transitioned into `Opus 160` stall fallback.
    pub fn enter_fallback(&mut self) {
        self.fallback_active = true;
    }

    /// Clear `Opus 160` fallback state (for example after restoring lossless FLAC).
    pub fn clear_fallback(&mut self) {
        self.fallback_active = false;
    }

    /// Borrow the scrobble tracker.
    pub const fn scrobble(&self) -> &ScrobbleTracker {
        &self.scrobble
    }

    /// Last audio clock generation tracked by the scrobbler for the active track.
    pub const fn scrobble_generation_id(&self) -> Option<u64> {
        self.scrobble.last_generation_id()
    }

    /// Record a user seek so skipped intervals never count toward scrobbling.
    pub fn notify_seek(&mut self, position_ms: u64) {
        self.scrobble.on_seek(position_ms);
    }

    /// Tick scrobble accumulation from the audio clock and active playback generation.
    pub fn tick_scrobble(
        &mut self,
        position_ms: u64,
        generation_id: u64,
        is_playing: bool,
    ) -> Option<TrackId> {
        self.scrobble
            .on_tick(position_ms, generation_id, is_playing)
    }

    /// Finalize scrobbling when a track reaches natural EOF.
    pub fn complete_track_scrobble(&mut self) -> Option<TrackId> {
        self.scrobble.on_track_ended()
    }

    /// Peek which track will play automatically after the active track ends.
    pub fn peek_next_auto(&self) -> Option<TrackId> {
        let visible = self.queue.visible_tracks();
        if visible.is_empty() {
            return None;
        }
        let cur = self.queue.current_index()?;
        match self.queue.repeat_mode() {
            RepeatMode::One => visible.get(cur).cloned(),
            RepeatMode::Off => visible.get(cur + 1).cloned(),
            RepeatMode::All => visible.get(cur + 1).or_else(|| visible.first()).cloned(),
        }
    }

    /// Check whether T-15s gapless lookahead should fire for the current queue
    /// generation. Fires at most once per `(queue_generation, next_track_id)` and
    /// automatically re-arms if any queue mutation bumps `queue.generation_id()`.
    pub fn check_preload(&mut self, position_ms: u64, duration_ms: u64) -> Option<(u64, TrackId)> {
        if duration_ms == 0 || duration_ms.saturating_sub(position_ms) > PRELOAD_LOOKAHEAD_MS {
            return None;
        }
        let next_id = self.peek_next_auto()?;
        let queue_gen = self.queue.generation_id();
        if let Some((sent_gen, sent_id)) = &self.preload_sent_for
            && *sent_gen == queue_gen
            && *sent_id == next_id
        {
            return None;
        }
        self.preload_sent_for = Some((queue_gen, next_id.clone()));
        Some((queue_gen, next_id))
    }

    /// Clear the recorded preload token explicitly (for example on manual retry).
    pub fn clear_preload_mark(&mut self) {
        self.preload_sent_for = None;
        self.pending_preload = None;
    }

    /// Advance to the next track (`auto == true` honors [`RepeatMode::One`]).
    pub fn advance_next(&mut self, auto: bool) -> Option<TrackId> {
        self.preload_sent_for = None;
        self.pending_preload = None;
        self.queue.advance_next(auto)
    }

    /// Step backward according to the 3-second restart rule.
    pub fn step_previous(&mut self, position_ms: u64) -> StepPrevious {
        self.preload_sent_for = None;
        self.pending_preload = None;
        self.queue.step_previous(position_ms)
    }

    /// Build a complete persisted [`SessionState`] snapshot.
    #[expect(
        clippy::too_many_arguments,
        reason = "session snapshot combines playback state with caller-owned layout preferences"
    )]
    pub fn snapshot_session(
        &self,
        server_id: Option<ServerId>,
        position_ms: u64,
        theme: ThemeMode,
        sidebar_open: bool,
        right_drawer_open: bool,
        right_tab: RightTab,
        output_device_id: Option<String>,
    ) -> SessionState {
        SessionState {
            server_id,
            queue: self.queue.visible_tracks(),
            current_index: self.queue.current_index(),
            position_ms,
            shuffle: self.queue.is_shuffled(),
            original_order: self.queue.original_order(),
            repeat: self.queue.repeat_mode(),
            volume: self.volume,
            theme,
            sidebar_open,
            right_drawer_open,
            right_tab,
            output_device_id,
            replay_gain_mode: self.replay_gain,
            ..SessionState::default()
        }
    }

    /// Restore queue, shuffle, repeat, volume, and ReplayGain from a saved [`SessionState`].
    pub fn restore_session(&mut self, state: &SessionState, _shuffle_seed: u64) {
        self.set_volume(state.volume);
        self.replay_gain = state.replay_gain_mode;
        // Preserve the already-shuffled visible order and exact playhead index
        // instead of re-shuffling and resetting `current_index` to 0.
        self.queue.restore_queue(
            state.queue.clone(),
            state.current_index,
            state.shuffle,
            &state.original_order,
            state.repeat,
        );
        self.fallback_active = false;
        self.preload_sent_for = None;
        self.pending_preload = None;
    }
}
