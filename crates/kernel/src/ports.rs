//! Pure Rust port traits implemented by Tier-1 edge and backend crates.

use crate::clock::PlaybackState;
use crate::failure::Fallible;
use crate::ids::{ArtId, PlaylistId, ServerId, TrackId};
use crate::model::{LyricsTrack, PlayQueue, Playlist, Track};
use crate::model_media::{Capabilities, StreamDecision, TranscodeCodec};
use crate::secret::Secret;

/// Negotiated client capabilities sent to a music server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientMediaCaps {
    /// Codecs the local audio engine can decode directly.
    pub direct_play_codecs: Vec<String>,
    /// Preferred server transcode codecs in priority order.
    pub transcode_targets: Vec<TranscodeCodec>,
    /// Optional bitrate ceiling in kbps.
    pub max_bitrate_kbps: Option<u32>,
    /// Optional channel ceiling.
    pub max_channels: Option<u8>,
    /// Optional sample rate ceiling in Hz.
    pub max_sample_rate: Option<u32>,
}

/// Protocol-agnostic music server backend port.
pub trait Backend: Send + Sync {
    /// Discover public server capabilities.
    ///
    /// # Errors
    /// Returns a classified [`crate::failure::ClientFailure`] on network, TLS,
    /// or protocol failures.
    fn capabilities(&self) -> Fallible<Capabilities>;

    /// Negotiate direct-play vs transcode streaming for `track_id`.
    ///
    /// # Errors
    /// Returns a classified failure if the track is missing or server rejects the request.
    fn stream_decision(
        &self,
        track_id: &TrackId,
        caps: &ClientMediaCaps,
    ) -> Fallible<StreamDecision>;

    /// Fetch available lyrics tracks for `track_id`.
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>>;

    /// Fetch the saved cross-device play queue, if any.
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn play_queue(&self) -> Fallible<Option<PlayQueue>>;

    /// Fetch one playlist with its ordered tracks.
    ///
    /// # Errors
    /// Returns a classified failure on network, auth, or `NotFound` errors.
    fn playlist(&self, playlist_id: &PlaylistId) -> Fallible<Playlist>;
}

/// Platform-agnostic real-time audio DSP pull interface.
///
/// Desktop (`cpal`) and mobile (`AVAudioEngine`, `Oboe`) audio callbacks pull
/// interleaved stereo `f32` samples through this port without allocating.
pub trait AudioDsp: Send {
    /// Render interleaved stereo `f32` PCM into `out`, returning the number of
    /// stereo frames filled.
    fn render_pcm(&mut self, out: &mut [f32]) -> usize;

    /// Apply a seek or track-change generation bump.
    fn set_generation(&mut self, generation_id: u64);
}

/// Per-server local mirror and offline bundle storage port.
pub trait CacheStore: Send + Sync {
    /// Look up a hydrated catalog track from the local SQLite mirror.
    ///
    /// # Errors
    /// Returns a storage failure if the local database cannot be read.
    fn track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<Option<Track>>;

    /// Return whether an atomic offline audio bundle exists for `track_id`.
    ///
    /// # Errors
    /// Returns a storage failure if the cache index cannot be queried.
    fn has_offline_track(&self, server: &ServerId, track_id: &TrackId) -> Fallible<bool>;

    /// Look up cached artwork bytes by `art_id` and requested pixel size.
    ///
    /// # Errors
    /// Returns a storage failure if disk access fails.
    fn artwork_bytes(
        &self,
        server: &ServerId,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<Vec<u8>>>;
}

/// OS keychain / credential vault port.
pub trait CredentialStore: Send + Sync {
    /// Persist a secret credential scoped to `server`.
    ///
    /// # Errors
    /// Returns a failure when the OS vault refuses the write.
    fn store(&self, server: &ServerId, secret: &Secret<String>) -> Fallible;

    /// Load a stored credential for `server`, or `None` when absent.
    ///
    /// # Errors
    /// Returns a failure when the OS vault cannot be accessed.
    fn load(&self, server: &ServerId) -> Fallible<Option<Secret<String>>>;

    /// Delete any stored credential for `server`.
    ///
    /// # Errors
    /// Returns a failure when removal fails.
    fn delete(&self, server: &ServerId) -> Fallible;
}

/// Now-playing metadata snapshot published to OS media controls (SMTC / MPRIS / Now Playing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsMediaMetadata {
    /// Active track id.
    pub track_id: TrackId,
    /// Display track title.
    pub title: String,
    /// Display artist string.
    pub artist: String,
    /// Display album title.
    pub album: String,
    /// Track duration in milliseconds.
    pub duration_ms: u64,
    /// Optional local file path to cached cover art (required by MPRIS).
    pub artwork_path: Option<String>,
}

/// OS media integration port (Windows SMTC, macOS Now Playing, Linux MPRIS).
pub trait OsMedia: Send + Sync {
    /// Update active track metadata shown in OS transport controls.
    fn set_metadata(&self, metadata: Option<&OsMediaMetadata>);

    /// Update transport playback state and timeline position in milliseconds.
    fn set_playback(&self, state: PlaybackState, position_ms: u64);
}
