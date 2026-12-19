//! Value types and constants shared by [`crate::clock::PlaybackClock`].

/// Default sample rate assumed before a track is loaded.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;

/// Maximum volume in milliscale (`1000` == 100%).
pub const MAX_VOLUME_MILLI: u16 = 1_000;

/// Upper bound on reported OS audio output latency in milliseconds.
pub const MAX_OUTPUT_LATENCY_MS: u32 = 500;

/// Discrete transport state mirrored inside [`crate::clock::PlaybackClock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlaybackState {
    /// No active playback.
    Stopped = 0,
    /// Audio frames are actively advancing.
    Playing = 1,
    /// Output is paused at the current playhead.
    Paused = 2,
    /// Waiting on network or decoder frames before resuming.
    Buffering = 3,
}

impl PlaybackState {
    pub(crate) const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Buffering,
            _ => Self::Stopped,
        }
    }
}

/// Outcome of a wait-free generation-scoped playhead advance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClockAdvance {
    /// Sample delta was applied to the active track generation.
    Applied,
    /// Active track generation had already moved past `expected_generation`.
    Stale,
    /// Another writer currently holds the seqlock; caller should carry frames forward.
    Contended,
}

/// Consistent point-in-time view read from [`crate::clock::PlaybackClock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockSnapshot {
    /// Consumed sample frames in the current track.
    pub position_samples: u64,
    /// Playback position in milliseconds derived from `position_samples`.
    pub position_ms: u64,
    /// Current stream sample rate in Hz.
    pub sample_rate: u32,
    /// Current track duration in milliseconds.
    pub duration_ms: u64,
    /// Monotonic generation bumped on seek, track switch, or queue mutation.
    pub generation_id: u64,
    /// Current transport state.
    pub state: PlaybackState,
    /// Volume in `0..=1000`.
    pub volume_milli: u16,
}

impl ClockSnapshot {
    /// Normalized playback fraction in `0.0..=1.0`.
    pub fn progress(self) -> f32 {
        if self.duration_ms == 0 {
            return 0.0;
        }
        let ratio = (u128::from(self.position_ms).min(u128::from(self.duration_ms)) * 1_000_000)
            / u128::from(self.duration_ms);
        let scaled = u32::try_from(ratio).unwrap_or(1_000_000);
        #[expect(
            clippy::cast_precision_loss,
            reason = "scaled is bounded to 0..=1_000_000 which fits exactly in f32 mantissa"
        )]
        let value = (scaled as f32) / 1_000_000.0;
        value.clamp(0.0, 1.0)
    }
}
