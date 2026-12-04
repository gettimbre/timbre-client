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

/// Fetched artwork bytes paired with its extracted Round 5 smoked palette.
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

/// Derive a deterministic storage-safe [`ServerId`] (`^[a-z0-9_-]{1,64}$`)
/// from a server base URL, appending a 12-char hex digest of the canonical
/// normalized URL (`scheme://authority/path`) so scheme, path, and long-hostname
/// variants never collide.
pub fn derive_server_id(base_url: &str) -> ServerId {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (scheme, rest) = match trimmed.find("://") {
        Some(idx) => (
            trimmed.get(..idx).unwrap_or("https"),
            trimmed.get(idx + 3..).unwrap_or(""),
        ),
        None => ("https", trimmed),
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (
            rest.get(..idx).unwrap_or("server"),
            rest.get(idx..).unwrap_or("").trim_end_matches('/'),
        ),
        None => (rest, ""),
    };
    let canonical = format!(
        "{}://{}{}",
        scheme.to_ascii_lowercase(),
        authority.to_ascii_lowercase(),
        path
    );
    let digest = fnv1a_avalanche_64(canonical.as_bytes());
    let suffix = format!("{:012x}", digest & 0xFFFF_FFFF_FFFF);

    let mut slug = String::from("srv-");
    for ch in authority.chars() {
        if slug.len() >= 44 {
            break;
        }
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            slug.push(lower);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') && slug.len() > 4 {
        slug.pop();
    }
    if slug.len() <= 4 {
        slug.push_str("local");
    }
    slug.push('-');
    slug.push_str(&suffix);
    ServerId::new(slug).unwrap_or_else(|_| fallback_server_id())
}

fn fnv1a_avalanche_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

fn fallback_server_id() -> ServerId {
    let mut out = None;
    for candidate in ["srv-local", "srv-default"] {
        if let Ok(id) = ServerId::new(candidate) {
            out = Some(id);
            break;
        }
    }
    match out {
        Some(id) => id,
        None => fallback_server_id(),
    }
}
