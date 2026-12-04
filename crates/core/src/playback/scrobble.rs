//! Scrobble eligibility tracker enforcing `min(duration / 2, 240s)` with a
//! `30s` floor, or `>= 80%` on track completion for tracks shorter than `30s`.

use timbre_client_kernel::TrackId;

/// Minimum playback duration threshold in milliseconds before mid-track scrobbling.
pub const SCROBBLE_MIN_MS: u64 = 30_000;
/// Maximum playback duration cap in milliseconds for long tracks (4 minutes).
pub const SCROBBLE_MAX_MS: u64 = 240_000;
/// Minimum percentage played on track end required for tracks shorter than 30 seconds.
pub const SCROBBLE_SHORT_PERCENT: u64 = 80;
/// Maximum unannounced clock jump counted as continuous playback (filters raw seeks).
const MAX_CONTINUOUS_TICK_MS: u64 = 5_000;

/// Exact mid-track scrobble threshold for tracks `>= 30 s`.
///
/// Computes `min(duration_ms / 2, 240_000)` with a `30_000 ms` floor; returns
/// `None` for tracks shorter than 30 seconds (which scrobble on track end when
/// `>= 80%` has been played).
pub const fn mid_track_scrobble_threshold_ms(duration_ms: u64) -> Option<u64> {
    if duration_ms < SCROBBLE_MIN_MS {
        return None;
    }
    let half = duration_ms / 2;
    let capped = if half > SCROBBLE_MAX_MS {
        SCROBBLE_MAX_MS
    } else {
        half
    };
    if capped < SCROBBLE_MIN_MS {
        Some(SCROBBLE_MIN_MS)
    } else {
        Some(capped)
    }
}

/// Pure scrobble eligibility tracker ensuring at most one scrobble per play
/// without crediting paused or seek-skipped intervals.
#[derive(Clone, Debug, Default)]
pub struct ScrobbleTracker {
    track_id: Option<TrackId>,
    duration_ms: u64,
    accumulated_ms: u64,
    last_clock_ms: Option<u64>,
    last_generation_id: Option<u64>,
    scrobbled: bool,
}

impl ScrobbleTracker {
    /// Create an idle scrobble tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset tracking for a newly started track play.
    pub fn reset_for_track(&mut self, track_id: TrackId, duration_ms: u64, initial_pos_ms: u64) {
        self.track_id = Some(track_id);
        self.duration_ms = duration_ms;
        self.accumulated_ms = 0;
        self.last_clock_ms = Some(initial_pos_ms);
        self.last_generation_id = None;
        self.scrobbled = false;
    }

    /// Clear active tracking when playback stops completely.
    pub fn clear(&mut self) {
        self.track_id = None;
        self.duration_ms = 0;
        self.accumulated_ms = 0;
        self.last_clock_ms = None;
        self.last_generation_id = None;
        self.scrobbled = false;
    }

    /// Notify the tracker that the user sought to `new_pos_ms` so jumped time is not credited.
    pub fn on_seek(&mut self, new_pos_ms: u64) {
        self.last_clock_ms = Some(new_pos_ms);
        self.last_generation_id = None;
    }

    /// Total continuous played milliseconds accumulated for the current track.
    pub const fn accumulated_ms(&self) -> u64 {
        self.accumulated_ms
    }

    /// Whether the current track play has already triggered a scrobble.
    pub const fn has_scrobbled(&self) -> bool {
        self.scrobbled
    }

    /// Last audio clock generation observed while tracking this track play.
    pub const fn last_generation_id(&self) -> Option<u64> {
        self.last_generation_id
    }

    /// Advance playback tracking from the audio clock. Any change in
    /// `generation_id` is treated as a seek or rate-switch discontinuity so
    /// skipped intervals are never credited. Returns `Some(TrackId)` once when
    /// the mid-track scrobble threshold is reached.
    pub fn on_tick(
        &mut self,
        clock_pos_ms: u64,
        generation_id: u64,
        is_playing: bool,
    ) -> Option<TrackId> {
        let track_id = self.track_id.as_ref()?;
        if !is_playing {
            self.last_clock_ms = None;
            self.last_generation_id = Some(generation_id);
            return None;
        }
        let gen_changed = self
            .last_generation_id
            .is_some_and(|prev_gen| prev_gen != generation_id);
        if !gen_changed
            && let Some(prev) = self.last_clock_ms
            && clock_pos_ms > prev
        {
            let delta = clock_pos_ms.saturating_sub(prev);
            if delta <= MAX_CONTINUOUS_TICK_MS {
                self.accumulated_ms = self.accumulated_ms.saturating_add(delta);
            }
        }
        self.last_clock_ms = Some(clock_pos_ms);
        self.last_generation_id = Some(generation_id);

        if self.scrobbled {
            return None;
        }
        let threshold = mid_track_scrobble_threshold_ms(self.duration_ms)?;
        if self.accumulated_ms >= threshold {
            self.scrobbled = true;
            return Some(track_id.clone());
        }
        None
    }

    /// Evaluate end-of-track scrobble eligibility (handles tracks `< 30 s` played
    /// `>= 80%`, plus final completion of longer tracks if the last tick missed).
    pub fn on_track_ended(&mut self) -> Option<TrackId> {
        let track_id = self.track_id.as_ref()?;
        if self.scrobbled || self.duration_ms == 0 {
            return None;
        }
        let eligible = match mid_track_scrobble_threshold_ms(self.duration_ms) {
            Some(threshold) => self.accumulated_ms >= threshold,
            None => {
                u128::from(self.accumulated_ms).saturating_mul(100)
                    >= u128::from(self.duration_ms)
                        .saturating_mul(u128::from(SCROBBLE_SHORT_PERCENT))
            }
        };
        if eligible {
            self.scrobbled = true;
            Some(track_id.clone())
        } else {
            None
        }
    }
}
