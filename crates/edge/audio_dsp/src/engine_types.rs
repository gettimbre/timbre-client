//! Request, handle, and outcome parameter types for [`crate::AudioEngine`].

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;
use timbre_client_kernel::{Fallible, ReplayGain};

use crate::events::failures;
use crate::ring::SharedControl;
use crate::source::AudioSource;
use crate::worker::WorkerCmd;

const SEEK_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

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

/// Cloneable seek handle allowing callers to perform track-scoped seeks without
/// holding any host-level mutex across decoder/HTTP latency.
#[derive(Clone)]
pub struct AudioSeekHandle {
    pub(crate) cmd_tx: Sender<WorkerCmd>,
    pub(crate) control: Arc<SharedControl>,
}

impl AudioSeekHandle {
    /// Seek within `expected_track_key` to `target_ms` with a bounded reply wait.
    ///
    /// # Errors
    /// Returns `audio_dsp.engine_closed` if the decoder worker has terminated.
    pub fn seek_ms_for_track(
        &self,
        expected_track_key: u64,
        target_ms: u64,
    ) -> Fallible<SeekResult> {
        let load_gen = self.control.load_generation();
        let Some(cancel_seq) = self
            .control
            .cancel_active_source_for_track(expected_track_key)
        else {
            return Ok(SeekResult::TrackStitchedAhead);
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.cmd_tx
            .send(WorkerCmd::Seek {
                target_ms,
                expected_track_key: Some(expected_track_key),
                generation_id: None,
                load_gen,
                cancel_seq,
                reply: Some(reply_tx),
            })
            .map_err(|_| failures::engine_closed())?;
        match reply_rx.recv_timeout(SEEK_REPLY_TIMEOUT) {
            Ok(outcome) => Ok(outcome),
            Err(RecvTimeoutError::Timeout) => {
                Ok(SeekResult::Applied(self.control.target_generation()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(failures::engine_closed()),
        }
    }
}
