//! Request and outcome parameter types for [`crate::AudioEngine`].

use timbre_client_kernel::ReplayGain;

use crate::source::AudioSource;

/// Parameters for loading a primary track into [`crate::AudioEngine`].
pub struct LoadTrack {
    /// Caller-assigned opaque track key mirrored in timeline markers and events.
    pub track_key: u64,
    /// Encoded audio byte source (memory, file, or streaming channel).
    pub source: AudioSource,
    /// ReplayGain metadata tags for loudness normalization and peak clamping.
    pub replay_gain: ReplayGain,
    /// Known track duration in milliseconds (`0` falls back to container headers).
    pub duration_ms: u64,
    /// Optional starting playback offset in milliseconds.
    pub start_offset_ms: u64,
}

/// Parameters for preloading the upcoming track for 0-sample gapless transition.
pub struct PreloadTrack {
    /// Caller-assigned opaque track key.
    pub track_key: u64,
    /// Encoded audio byte source.
    pub source: AudioSource,
    /// ReplayGain metadata tags.
    pub replay_gain: ReplayGain,
    /// Known track duration in milliseconds (`0` falls back to container headers).
    pub duration_ms: u64,
    /// Queue generation token guarding against stale preloads after queue edits.
    pub queue_generation: u64,
}

/// Parameters for splicing a stall-recovery fallback stream (`Opus 160`) into active playback.
pub struct FallbackSplice {
    /// Active track key being recovered.
    pub track_key: u64,
    /// Fallback transcoded audio stream (typically Ogg Opus 160 kbps).
    pub source: AudioSource,
    /// Exact start timestamp reported by the server's `X-Timbre-Start-Ms` header.
    pub actual_start_ms: u64,
    /// ReplayGain metadata tags.
    pub replay_gain: ReplayGain,
    /// Known track duration in milliseconds.
    pub duration_ms: u64,
}

/// Outcome of a track-scoped seek via [`crate::AudioEngine::seek_ms_for_track`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekResult {
    /// Seek was applied to the expected active track (or superseded by a newer command).
    Applied(u64),
    /// The decoder had already finished or gaplessly stitched past the expected track.
    TrackStitchedAhead,
}
