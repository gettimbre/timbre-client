//! Audio output device descriptor and lock-free playback lifecycle events
//! shared between the DSP engine, desktop audio driver, and UI shell.

use crate::FailureCode;

/// Coarse playback lifecycle and diagnostic events emitted over bounded lock-free rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioEvent {
    /// A track reached the DAC and began rendering audio.
    TrackStarted {
        /// Caller-assigned opaque track key.
        track_key: u64,
        /// Generation token active when the track started.
        generation_id: u64,
        /// Output sample rate in Hz.
        sample_rate: u32,
        /// Track duration in milliseconds.
        duration_ms: u64,
    },
    /// A track reached its final sample at the DAC.
    TrackEnded {
        /// Caller-assigned opaque track key.
        track_key: u64,
        /// Generation token active when the track ended.
        generation_id: u64,
    },
    /// The real-time audio sink underran mid-track while playing.
    StallDetected {
        /// Active track key that experienced underrun.
        track_key: u64,
        /// Active generation token.
        generation_id: u64,
    },
    /// A stall-recovery fallback stream reached the DAC splice boundary.
    FallbackSpliced {
        /// Active track key.
        track_key: u64,
        /// Active generation token.
        generation_id: u64,
        /// Server-reported `X-Timbre-Start-Ms` alignment position.
        actual_start_ms: u64,
    },
    /// The decoder thread encountered an error opening or reading a track.
    DecoderError {
        /// Track key that failed.
        track_key: u64,
        /// Generation token when the failure occurred.
        generation_id: u64,
        /// Stable client failure code.
        code: FailureCode,
    },
}

/// Host audio output device descriptor for settings UI and hot-switching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// Stable serialized device identifier string (`"<host>:<id>"`).
    pub id: String,
    /// Human-readable device display name.
    pub name: String,
    /// Whether this device is currently the OS default output device.
    pub is_default: bool,
    /// Device default output sample rate in Hz.
    pub default_sample_rate: u32,
}
