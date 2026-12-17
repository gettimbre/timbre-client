//! OS-neutral MPRIS2 state snapshots, transport commands, and pure conversions.

use std::fmt::Write as _;
use std::path::Path;
use timbre_client_kernel::ArtId;
use url::Url;

/// Canonical D-Bus well-known bus name prefix required by the MPRIS2 spec.
pub const BUS_NAME_PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Primary D-Bus well-known name requested by `timbre-desktop`.
pub const DEFAULT_BUS_NAME: &str = "org.mpris.MediaPlayer2.timbre";
/// Required MPRIS2 object path.
pub const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
/// Human-readable player name reported via `org.mpris.MediaPlayer2.Identity`.
pub const IDENTITY: &str = "Timbre";
/// Desktop entry basename matching the GPUI Wayland `app_id` and `.desktop` WM class.
pub const DESKTOP_ENTRY: &str = "app.timbre.desktop";

/// Discrete `org.mpris.MediaPlayer2.Player.PlaybackStatus` value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MprisPlaybackStatus {
    /// Audio is actively playing (or buffering toward playback).
    Playing,
    /// Playback is paused at the active track position.
    Paused,
    /// Playback is stopped.
    #[default]
    Stopped,
}

impl MprisPlaybackStatus {
    /// Wire string defined by the MPRIS2 specification.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
}

/// Discrete `org.mpris.MediaPlayer2.Player.LoopStatus` value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MprisLoopStatus {
    /// Repeat disabled.
    #[default]
    None,
    /// Repeat the current track.
    Track,
    /// Repeat the active queue/playlist.
    Playlist,
}

impl MprisLoopStatus {
    /// Wire string defined by the MPRIS2 specification.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Track => "Track",
            Self::Playlist => "Playlist",
        }
    }

    /// Parse a wire `LoopStatus` string from D-Bus.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "None" => Some(Self::None),
            "Track" => Some(Self::Track),
            "Playlist" => Some(Self::Playlist),
            _ => None,
        }
    }
}

/// Track metadata exported through `org.mpris.MediaPlayer2.Player.Metadata`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MprisTrack {
    /// Monotonic playback instance key (0 when synthesized outside a session).
    pub track_key: u64,
    /// Timbre opaque track identifier.
    pub track_id: String,
    /// Display title (`xesam:title`).
    pub title: String,
    /// Credited track artists (`xesam:artist`).
    pub artists: Vec<String>,
    /// Containing album name (`xesam:album`).
    pub album: String,
    /// Credited album artists (`xesam:albumArtist`).
    pub album_artists: Vec<String>,
    /// Genre labels (`xesam:genre`).
    pub genres: Vec<String>,
    /// Track number within disc (`xesam:trackNumber`).
    pub track_number: Option<u32>,
    /// Disc number (`xesam:discNumber`).
    pub disc_number: Option<u32>,
    /// Track duration in milliseconds (`mpris:length` in microseconds).
    pub duration_ms: u64,
    /// Cover artwork identifier resolved on the worker thread into `art_url`.
    pub cover_art_id: Option<ArtId>,
    /// Resolved `file://...` URI to the cached artwork file, when available on disk.
    pub art_url: Option<String>,
}

impl MprisTrack {
    /// Deterministic D-Bus `ObjectPath` exported under `mpris:trackid`.
    pub fn object_path(&self) -> String {
        build_track_object_path(self.track_key, &self.track_id)
    }
}

/// Full player state published to `org.mpris.MediaPlayer2.Player`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent MPRIS2 Player capability and shuffle boolean properties"
)]
#[derive(Clone, Debug)]
pub struct MprisState {
    /// Current playback state.
    pub status: MprisPlaybackStatus,
    /// Active track metadata, or `None` when no track is loaded.
    pub track: Option<MprisTrack>,
    /// Linear UI volume in `0.0..=1.0`.
    pub volume: f32,
    /// Current repeat mode.
    pub loop_status: MprisLoopStatus,
    /// Whether queue shuffle is active.
    pub shuffle: bool,
    /// Whether `Next()` can advance to another track.
    pub can_go_next: bool,
    /// Whether `Previous()` can restart or move backward.
    pub can_go_previous: bool,
    /// Whether `Play()` can start or resume playback.
    pub can_play: bool,
    /// Whether `Pause()` can pause active playback.
    pub can_pause: bool,
    /// Whether `Seek()` / `SetPosition()` are supported for the current track.
    pub can_seek: bool,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            status: MprisPlaybackStatus::Stopped,
            track: None,
            volume: 0.85,
            loop_status: MprisLoopStatus::None,
            shuffle: false,
            can_go_next: false,
            can_go_previous: false,
            can_play: false,
            can_pause: false,
            can_seek: false,
        }
    }
}

impl MprisState {
    /// Quantized volume in `0..=1000` milliscale for stable change detection.
    pub fn volume_milli(&self) -> u16 {
        volume_to_milli(self.volume)
    }

    /// Rounded `f64` volume in `0.0..=1.0` exported over D-Bus.
    pub fn volume_f64(&self) -> f64 {
        f64::from(self.volume_milli()) / 1_000.0
    }
}

/// Inbound control command received from a D-Bus MPRIS2 client.
#[derive(Clone, Debug, PartialEq)]
pub enum MprisCommand {
    /// Start or resume playback (`Play`).
    Play,
    /// Pause active playback (`Pause`).
    Pause,
    /// Toggle between playing and paused (`PlayPause`).
    PlayPause,
    /// Stop playback (`Stop`).
    Stop,
    /// Advance to the next track (`Next`).
    Next,
    /// Restart track or step to previous track (`Previous`).
    Previous,
    /// Seek relative to the current position in microseconds (`Seek`).
    Seek {
        /// Signed relative seek offset in microseconds.
        offset_us: i64,
    },
    /// Seek to an absolute position in microseconds for `track_path` (`SetPosition`).
    SetPosition {
        /// `mpris:trackid` object path supplied by the caller.
        track_path: String,
        /// Target absolute position in microseconds.
        position_us: i64,
    },
    /// Set linear UI volume (`0.0..=1.0`).
    SetVolume(f32),
    /// Enable or disable queue shuffle.
    SetShuffle(bool),
    /// Update queue repeat mode.
    SetLoopStatus(MprisLoopStatus),
    /// Raise and focus the desktop window (`org.mpris.MediaPlayer2.Raise`).
    Raise,
    /// Quit the desktop application cleanly (`org.mpris.MediaPlayer2.Quit`).
    Quit,
}

/// Resolution of a relative `Seek(offset_us)` request per MPRIS2 rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekAction {
    /// Seeking is disabled (no active track or zero duration).
    Ignore,
    /// Seek to the target position in milliseconds (clamped at 0).
    SeekTo(u64),
    /// Offset crossed the end of the track; advance as if `Next()` was called.
    AdvanceNext,
}

/// Startup configuration for [`crate::MprisService`].
#[derive(Clone, Debug, Default)]
pub struct MprisConfig {
    /// Optional explicit D-Bus well-known name (primarily for integration tests).
    /// When `None`, requests [`DEFAULT_BUS_NAME`] and falls back to
    /// `org.mpris.MediaPlayer2.timbre.instance<pid>`.
    pub bus_name: Option<String>,
}

/// Build a D-Bus-valid `ObjectPath` string for `mpris:trackid`.
pub fn build_track_object_path(track_key: u64, track_id: &str) -> String {
    if track_key > 0 {
        return format!("/app/timbre/desktop/track/k{track_key}");
    }
    if track_id.is_empty() {
        return "/app/timbre/desktop/track/empty".to_owned();
    }
    let mut out = String::from("/app/timbre/desktop/track/id_");
    for byte in track_id.as_bytes() {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Convert milliseconds to signed microseconds, saturating at `i64::MAX`.
pub fn ms_to_us(ms: u64) -> i64 {
    i64::try_from(u128::from(ms) * 1_000).unwrap_or(i64::MAX)
}

/// Compute the MPRIS2-compliant target for `Seek(offset_us)`.
///
/// Negative results clamp to `0 ms`, while offsets reaching or exceeding the
/// track length advance to the next track.
pub fn compute_seek_target(current_ms: u64, duration_ms: u64, offset_us: i64) -> SeekAction {
    if duration_ms == 0 {
        return SeekAction::Ignore;
    }
    let pos_micros = i128::from(current_ms) * 1_000;
    let len_micros = i128::from(duration_ms) * 1_000;
    let next_micros = pos_micros + i128::from(offset_us);
    if next_micros <= 0 {
        return SeekAction::SeekTo(0);
    }
    if next_micros >= len_micros {
        return SeekAction::AdvanceNext;
    }
    let clamped_ms = u64::try_from(next_micros / 1_000).unwrap_or(duration_ms);
    SeekAction::SeekTo(clamped_ms)
}

/// Convert a local filesystem path into an RFC 8089 `file://` URL string.
pub fn path_to_file_url(path: &Path) -> Option<String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    Url::from_file_path(abs).ok().map(String::from)
}

/// Clamp an inbound D-Bus `Volume` (`f64`) to a valid finite `0.0..=1.0` `f32`.
///
/// Returns `None` for `NaN`; negative values clamp to `0.0` per the MPRIS2 spec.
pub fn clamp_volume_f32(raw: f64) -> Option<f32> {
    if raw.is_nan() {
        return None;
    }
    let clamped = raw.clamp(0.0, 1.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped is bounded to 0.0..=1.0 where f32 precision exceeds audio step resolution"
    )]
    Some(clamped as f32)
}

/// Convert a `0.0..=1.0` linear volume to `0..=1000` milliscale.
pub fn volume_to_milli(volume: f32) -> u16 {
    if !volume.is_finite() {
        return 0;
    }
    let scaled = (volume.clamp(0.0, 1.0) * 1_000.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "scaled is finite and bounded within 0.0..=1000.0"
    )]
    let raw = scaled as u16;
    raw.min(1_000)
}
