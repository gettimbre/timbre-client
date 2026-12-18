//! Retry and auto-skip policy for streams that fail to start or break midway.

use timbre_client_kernel::TrackId;

/// Reconnects at the current position before a broken stream is reported.
pub const MAX_RECONNECTS: u8 = 2;
/// Pause before retrying a track that failed at its start.
pub const START_RETRY_DELAY_MS: u64 = 400;
/// Pause before skipping a track that would not start.
pub const AUTO_SKIP_DELAY_MS: u64 = 1_200;
/// Failed tracks skipped in a row before playback stops for good.
pub const MAX_AUTO_SKIPS: u8 = 3;
/// Uninterrupted playback after which a stream counts as healthy again.
pub const HEALTHY_PLAYBACK_MS: u64 = 10_000;
const RECONNECT_DELAYS_MS: [u64; 2] = [250, 1_000];

/// Where the failure happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureStage {
    /// The stream never produced sound.
    Start,
    /// The stream broke while playing.
    MidTrack,
}

/// What to do about a failed stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResilienceStep {
    /// Reopen the same track at the position of the failure.
    Reconnect {
        /// 1-based attempt number.
        attempt: u8,
        /// Wait before the attempt.
        delay_ms: u64,
    },
    /// Open the same track again from where it was asked to start.
    RetryStart {
        /// Wait before the attempt.
        delay_ms: u64,
    },
    /// Move on to the next queued track.
    SkipToNext {
        /// Wait before the skip.
        delay_ms: u64,
    },
    /// Stop and show the failure.
    GiveUp,
}

/// Attempt counters for the current track and the current run of skips.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaybackResilience {
    track: Option<TrackId>,
    reconnects: u8,
    start_retried: bool,
    skips: u8,
    played_from_ms: Option<u64>,
}

impl PlaybackResilience {
    /// Forget every attempt; call when the user picks a track themselves.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Decide the next step after `track` failed.
    pub fn on_failure(
        &mut self,
        track: &TrackId,
        stage: FailureStage,
        has_next: bool,
    ) -> ResilienceStep {
        self.follow(track);
        self.played_from_ms = None;
        // A reconnect that cannot even open is still the same broken stream.
        if stage == FailureStage::MidTrack || self.reconnects > 0 {
            let delay = RECONNECT_DELAYS_MS.get(usize::from(self.reconnects));
            return match delay {
                Some(&delay_ms) if self.reconnects < MAX_RECONNECTS => {
                    self.reconnects += 1;
                    ResilienceStep::Reconnect {
                        attempt: self.reconnects,
                        delay_ms,
                    }
                }
                _ => ResilienceStep::GiveUp,
            };
        }
        if !self.start_retried {
            self.start_retried = true;
            return ResilienceStep::RetryStart {
                delay_ms: START_RETRY_DELAY_MS,
            };
        }
        if has_next && self.skips < MAX_AUTO_SKIPS {
            self.skips += 1;
            return ResilienceStep::SkipToNext {
                delay_ms: AUTO_SKIP_DELAY_MS,
            };
        }
        ResilienceStep::GiveUp
    }

    /// Feed the playhead while `track` is audible; enough clean playback
    /// restores the full budget.
    pub fn on_progress(&mut self, track: &TrackId, position_ms: u64) {
        if self.reconnects == 0 && !self.start_retried && self.skips == 0 {
            return;
        }
        self.follow(track);
        match self.played_from_ms {
            Some(from) if position_ms >= from => {
                if position_ms - from >= HEALTHY_PLAYBACK_MS {
                    self.reset();
                }
            }
            _ => self.played_from_ms = Some(position_ms),
        }
    }

    fn follow(&mut self, track: &TrackId) {
        if self.track.as_ref() != Some(track) {
            self.track = Some(track.clone());
            self.reconnects = 0;
            self.start_retried = false;
            self.played_from_ms = None;
        }
    }
}
