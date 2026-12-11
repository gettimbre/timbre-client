//! Core catalog, folder, playlist, lyrics, queue, and bookmark models.

use crate::ids::{AlbumId, ArtId, ArtistId, FolderId, PlaylistId, TrackId};

/// Credited artist entry on an album or track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credit {
    /// Linked artist id.
    pub artist_id: ArtistId,
    /// Credited display name.
    pub artist_name: String,
    /// Role name (`"artist"`, `"albumartist"`, `"composer"`, ...).
    pub role: String,
    /// Instrument or role specialization.
    pub sub_role: Option<String>,
    /// Verbatim join separator between this credit and the next.
    pub join_phrase: String,
}

/// Full or partial calendar release date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemDate {
    /// Year of release.
    pub year: u32,
    /// Month (`1..=12`), when known.
    pub month: Option<u8>,
    /// Day (`1..=31`), when known.
    pub day: Option<u8>,
}

/// Disc subtitle and optional disc-specific cover art.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscTitle {
    /// Disc number.
    pub disc: u32,
    /// Disc subtitle.
    pub title: String,
    /// Optional artwork id for this disc.
    pub cover_art_id: Option<ArtId>,
}

/// Classical movement metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Movement {
    /// Movement title, when tagged.
    pub name: Option<String>,
    /// Movement index within the work.
    pub number: Option<u32>,
    /// Total movements in the work.
    pub total: Option<u32>,
}

/// ReplayGain tags for loudness normalization and peak limiting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReplayGain {
    /// Track gain in decibels.
    pub track_gain: Option<f64>,
    /// Track peak amplitude ratio.
    pub track_peak: Option<f64>,
    /// Album gain in decibels.
    pub album_gain: Option<f64>,
    /// Album peak amplitude ratio.
    pub album_peak: Option<f64>,
}

/// Content advisory flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExplicitStatus {
    /// Explicitly marked as neither explicit nor clean.
    None,
    /// Explicit lyrics/content.
    Explicit,
    /// Clean/edited release.
    Clean,
}

/// Compilation provenance reported by the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompilationKind {
    /// Tagged explicitly as a compilation.
    Tag,
    /// Derived from multi-artist album structure.
    Derived,
}

/// Scanned artist record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artist {
    /// Opaque artist id.
    pub id: ArtistId,
    /// Display name.
    pub name: String,
    /// Tagged sort name.
    pub sort_name: Option<String>,
    /// Normalized browse order key.
    pub order_name: String,
    /// `MusicBrainz` artist id.
    pub musicbrainz_id: Option<String>,
    /// Credit roles held by this artist.
    pub roles: Vec<String>,
    /// Number of credited albums.
    pub album_count: u64,
    /// Selected cover art id.
    pub cover_art_id: Option<ArtId>,
}

/// Scanned album record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    /// Opaque album id.
    pub id: AlbumId,
    /// Display title.
    pub name: String,
    /// Tagged sort name.
    pub sort_name: Option<String>,
    /// Normalized browse order key.
    pub order_name: String,
    /// Display album artist text.
    pub display_artist: String,
    /// Ordered credits on the album.
    pub credits: Vec<Credit>,
    /// `MusicBrainz` release id.
    pub musicbrainz_id: Option<String>,
    /// `MusicBrainz` release-group id.
    pub release_group_id: Option<String>,
    /// Tagged edition/version.
    pub version: Option<String>,
    /// Tagged release types.
    pub release_types: Vec<String>,
    /// Compilation provenance.
    pub compilation: Option<CompilationKind>,
    /// Tagged release year.
    pub year: Option<u32>,
    /// Original release date.
    pub original_release_date: Option<ItemDate>,
    /// Date of this release.
    pub release_date: Option<ItemDate>,
    /// Disc subtitles in disc order.
    pub disc_titles: Vec<DiscTitle>,
    /// Release record labels.
    pub record_labels: Vec<String>,
    /// Tagged moods.
    pub moods: Vec<String>,
    /// Genre display names.
    pub genres: Vec<String>,
    /// Content advisory status.
    pub explicit_status: Option<ExplicitStatus>,
    /// Selected cover art id.
    pub cover_art_id: Option<ArtId>,
    /// Track count on the album.
    pub song_count: u64,
    /// Combined duration in milliseconds.
    pub duration_ms: u64,
    /// First-indexed timestamp in Unix milliseconds.
    pub created_at_ms: u64,
}

/// Scanned audio track record aligned with Timbre `/api/v1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Opaque track id.
    pub id: TrackId,
    /// Track title.
    pub title: String,
    /// Tagged sort title.
    pub sort_name: Option<String>,
    /// Containing album id.
    pub album_id: AlbumId,
    /// Containing album display name.
    pub album: String,
    /// Display artist text.
    pub display_artist: String,
    /// Display album artist text.
    pub display_album_artist: String,
    /// Display composer text.
    pub display_composer: String,
    /// Ordered artist and contributor credits.
    pub credits: Vec<Credit>,
    /// Track number within disc.
    pub track_number: Option<u32>,
    /// Disc number.
    pub disc_number: Option<u32>,
    /// Release year.
    pub year: Option<u32>,
    /// Genre display names.
    pub genres: Vec<String>,
    /// `MusicBrainz` recording id.
    pub musicbrainz_id: Option<String>,
    /// Tagged ISRCs.
    pub isrc: Vec<String>,
    /// Tagged moods.
    pub moods: Vec<String>,
    /// Tempo in BPM.
    pub bpm: Option<u32>,
    /// Tagged comment.
    pub comment: Option<String>,
    /// Media type.
    pub media_type: Option<String>,
    /// Content advisory status.
    pub explicit_status: Option<ExplicitStatus>,
    /// Classical movement entries.
    pub movements: Vec<Movement>,
    /// Tagged groupings.
    pub groupings: Vec<String>,
    /// Tagged work titles.
    pub works: Vec<String>,
    /// Whether tags prefer showing movement metadata over title.
    pub show_movement: Option<bool>,
    /// ReplayGain loudness metadata.
    pub replay_gain: ReplayGain,
    /// Selected artwork id.
    pub cover_art_id: Option<ArtId>,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// Encoded file size in bytes.
    pub size: u64,
    /// Audio bitrate in kbps.
    pub bitrate_kbps: Option<u32>,
    /// Sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Audio channel count.
    pub channels: Option<u8>,
    /// Bits per sample.
    pub bit_depth: Option<u8>,
    /// Lowercase file extension.
    pub suffix: String,
    /// Canonical file container identifier (`"flac"`, `"mp4"`, `"ogg"`, ...).
    pub container: Option<String>,
    /// Canonical audio codec identifier (`"flac"`, `"aac"`, `"alac"`, `"opus"`, ...).
    pub codec: Option<String>,
    /// Deterministic file validator derived from `(mtime, size)` for cache invalidation.
    pub validator: Option<String>,
    /// First-indexed timestamp in Unix milliseconds.
    pub created_at_ms: u64,
}

impl Track {
    /// Containing album, or `None` for tracks without one.
    pub fn known_album_id(&self) -> Option<&AlbumId> {
        Some(&self.album_id).filter(|id| !id.is_unknown())
    }

    /// Stable seed for placeholder cover art: the album, or the track itself
    /// when it has none so album-less tracks do not share one sleeve.
    pub fn art_seed(&self) -> &str {
        self.known_album_id()
            .map_or_else(|| self.id.as_str(), AlbumId::as_str)
    }
}

/// One direct child inside a scanned music folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderEntry {
    /// Visible subdirectory.
    Folder {
        /// Opaque folder id.
        id: FolderId,
        /// Directory name.
        name: String,
    },
    /// Indexed audio file linked to a track.
    Audio {
        /// File name.
        name: String,
        /// Linked catalog track id.
        track_id: TrackId,
    },
    /// Recognized image file.
    Image {
        /// File name.
        name: String,
    },
    /// Lyrics sidecar file.
    Lyrics {
        /// File name.
        name: String,
    },
}

/// Playlist metadata summary without track entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistSummary {
    /// Opaque playlist id.
    pub id: PlaylistId,
    /// Display title.
    pub name: String,
    /// Optional description.
    pub comment: Option<String>,
    /// Canonical owning user name.
    pub owner: String,
    /// Whether other users may view this playlist.
    pub public: bool,
    /// Number of visible entries.
    pub song_count: u64,
    /// Combined duration in milliseconds.
    pub duration_ms: u64,
    /// Creation timestamp in Unix milliseconds.
    pub created_at_ms: u64,
    /// Optimistic concurrency token in Unix milliseconds.
    pub updated_at_ms: u64,
}

/// Playlist summary paired with ordered track ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    /// Playlist summary metadata.
    pub summary: PlaylistSummary,
    /// Ordered track ids (duplicates preserved).
    pub track_ids: Vec<TrackId>,
}

/// One timed word or fragment within an Enhanced LRC lyric line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordCue {
    /// Display offset from track start in milliseconds.
    pub start_ms: u64,
    /// Fragment text.
    pub text: String,
}

/// One timed or untimed line in a lyrics track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsLine {
    /// Display offset from track start in milliseconds, when synced.
    pub start_ms: Option<u64>,
    /// Full line text.
    pub text: String,
    /// Inline word cues in text order (empty for plain synced/unsynced LRC).
    pub words: Vec<WordCue>,
}

/// One lyrics track (language/variant).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsTrack {
    /// Optional language label.
    pub language: Option<String>,
    /// Optional tag description.
    pub description: Option<String>,
    /// Whether lines carry timestamps.
    pub synced: bool,
    /// Lines in display order.
    pub lines: Vec<LyricsLine>,
}

/// Cross-device persisted play queue snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayQueue {
    /// Ordered track ids.
    pub track_ids: Vec<TrackId>,
    /// Zero-based index of the active track.
    pub current_index: Option<usize>,
    /// Playhead position in milliseconds.
    pub position_ms: u64,
    /// Client label that last wrote this queue.
    pub changed_by: String,
    /// Last-updated timestamp in Unix milliseconds.
    pub changed_at_ms: u64,
}

/// Saved playback bookmark on a track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    /// Target track id.
    pub track_id: TrackId,
    /// Saved playhead offset in milliseconds.
    pub position_ms: u64,
    /// Optional note.
    pub comment: Option<String>,
    /// Creation timestamp in Unix milliseconds.
    pub created_at_ms: u64,
    /// Last-updated timestamp in Unix milliseconds.
    pub updated_at_ms: u64,
}
