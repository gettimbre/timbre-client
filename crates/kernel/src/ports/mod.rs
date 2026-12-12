//! Pure Rust port traits implemented by Tier-1 edge and backend crates.

mod backend;
mod provider_catalog;
mod provider_setup;
mod storage;

pub use backend::{Backend, ClientMediaCaps};
pub use provider_catalog::ProviderCatalog;
pub use provider_setup::ProviderSetupPort;
pub use storage::CacheStore;

use crate::clock::PlaybackState;
use crate::failure::Fallible;
use crate::ids::{ServerId, TrackId};
use crate::secret::Secret;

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

/// TOFU (Trust On First Use) SHA-256 certificate pin store for LAN servers.
pub trait TofuPinStore: Send + Sync {
    /// Return the pinned lowercase SHA-256 hex digest for `host_port`, if any.
    fn pin_for(&self, host_port: &str) -> Option<String>;

    /// Persist a trusted lowercase SHA-256 hex digest for `host_port`.
    ///
    /// # Errors
    /// Returns a failure when the pin cannot be saved.
    fn save_pin(&self, host_port: &str, sha256_hex: &str, pinned_at_ms: u64) -> Fallible;

    /// Remove any stored pin for `host_port`.
    ///
    /// # Errors
    /// Returns a failure when removal fails.
    fn remove_pin(&self, host_port: &str) -> Fallible;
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
