//! Public queue enums, constants, and deterministic shuffle helper.

use timbre_client_kernel::TrackId;

/// Playhead threshold above which "previous" restarts the active track.
pub const PREVIOUS_RESTART_THRESHOLD_MS: u64 = 3_000;

/// Three-state repeat mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RepeatMode {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Wrap from the end of the queue back to the beginning.
    All,
    /// Repeat the active track automatically when it ends.
    One,
}

impl RepeatMode {
    /// Cycle `Off -> All -> One -> Off`.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Outcome of stepping backward in the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepPrevious {
    /// Queue has no active track.
    Empty,
    /// Keep the active track and seek its playhead back to `0`.
    RestartTrack(TrackId),
    /// Switched to an earlier track in the queue.
    Changed(TrackId),
}

pub(crate) fn fisher_yates(items: &mut [u64], seed: u64) {
    let mut state = if seed == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        seed
    };
    let mut i = items.len();
    while i > 1 {
        i -= 1;
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let bound = u64::try_from(i + 1).unwrap_or(1);
        let swap_idx = usize::try_from(state % bound).unwrap_or(0);
        items.swap(i, swap_idx);
    }
}
