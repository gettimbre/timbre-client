//! Per-track synced lyrics timing offset persistence port layered onto [`super::AppHost`].

use timbre_client_kernel::{Fallible, TrackId};

/// Persistence hook for per-track synced lyrics calibration offsets.
pub trait LyricsHost: Send + Sync {
    /// Read the saved timing offset (in milliseconds) for `track_id`, defaulting to `0`.
    ///
    /// # Errors
    /// Returns a storage failure if the active profile database cannot be queried.
    fn lyrics_offset_ms(&self, _track_id: &TrackId) -> Fallible<i32> {
        Ok(0)
    }

    /// Persist or clear (`offset_ms == 0`) the timing offset for `track_id`.
    ///
    /// # Errors
    /// Returns a storage failure if the write fails.
    fn set_lyrics_offset_ms(&self, _track_id: &TrackId, _offset_ms: i32) -> Fallible {
        Ok(())
    }
}
