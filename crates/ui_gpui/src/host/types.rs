//! Data transfer structs and server-id derivation shared across `AppHost`.

use timbre_client_core::SessionState;
use timbre_client_kernel::{
    Album, AuthCredential, AuthMe, AuthMode, FavoriteKind, ServerId, SmokedPalette, Track,
};

/// Saved server profile shown on onboarding and server switcher surfaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedServer {
    /// Filesystem-safe profile identifier (`^[a-z0-9_-]{1,64}$`).
    pub server_id: ServerId,
    /// Human-readable server label.
    pub name: String,
    /// Server base URL (`https://...` or `http://...`).
    pub base_url: String,
    /// Configured authentication mode.
    pub auth_mode: AuthMode,
    /// Last authenticated username, if known.
    pub username: Option<String>,
}

/// Parameters for connecting and authenticating against a Timbre server.
#[derive(Clone, Debug)]
pub struct ConnectParams {
    /// Optional explicit server id (derived cleanly from `base_url` when `None`).
    pub server_id: Option<ServerId>,
    /// Optional friendly server display name.
    pub name: Option<String>,
    /// Server base URL.
    pub base_url: String,
    /// Chosen authentication mode.
    pub auth_mode: AuthMode,
    /// Secret credential (API device key, bearer token, or `None` for forwarded auth).
    pub credential: AuthCredential,
}

/// Summary of a completed multi-domain sync run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSummary {
    /// Number of catalog pages applied.
    pub catalog_pages: usize,
    /// Number of playlist pages applied.
    pub playlist_pages: usize,
    /// Number of activity pages applied.
    pub activity_pages: usize,
    /// Number of deleted catalog tracks pruned locally.
    pub tracks_pruned: usize,
}

/// Established server session returned after connecting online or offline.
#[derive(Clone, Debug)]
pub struct ConnectedSession {
    /// Connected server profile metadata.
    pub server: SavedServer,
    /// Authenticated identity when connected online.
    pub auth_me: Option<AuthMe>,
    /// `true` when operating strictly against the local offline mirror.
    pub offline: bool,
    /// Initial sync summary when online sync ran.
    pub sync: Option<SyncSummary>,
    /// Count of committed offline audio bundles on disk.
    pub offline_track_count: usize,
}

/// Starred albums, starred tracks, and raw `(kind, id)` set for quick lookup.
#[derive(Clone, Debug, Default)]
pub struct FavoritesSnapshot {
    /// Starred albums.
    pub albums: Vec<Album>,
    /// Starred tracks.
    pub tracks: Vec<Track>,
    /// All starred entity keys `(FavoriteKind, entity_id)`.
    pub favorite_ids: Vec<(FavoriteKind, String)>,
}

/// Fetched artwork bytes paired with its extracted smoked palette.
#[derive(Clone, Debug)]
pub struct ArtworkAsset {
    /// Encoded image bytes (`PNG`, `JPEG`, or `WebP`).
    pub bytes: Vec<u8>,
    /// Deterministically extracted dark-smoked palette for `Song` theme.
    pub palette: Option<SmokedPalette>,
}

/// Result of an async [`crate::host::AppHost::play_track`] request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayTrackOutcome {
    /// Track loaded into the audio engine under `generation`.
    Started {
        /// Audio clock generation created by loading this track.
        generation: u64,
    },
    /// Superseded by a newer track selection, `stop()`, or `logout()` before loading.
    Superseded,
}

/// Persisted UI preferences, saved servers, and playback session snapshot.
#[derive(Clone, Debug, Default)]
pub struct UiPrefs {
    /// Saved server profiles.
    pub servers: Vec<SavedServer>,
    /// Last active server id.
    pub last_server_id: Option<ServerId>,
    /// Persisted playback queue, theme, volume, layout, and audio device state.
    pub session: SessionState,
}

pub use timbre_client_kernel::derive_server_id;
