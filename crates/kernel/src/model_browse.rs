//! Pagination, browsing, folder, activity mutation, and playlist edit models.

use crate::ids::{ArtistId, FolderId, TrackId};
use crate::model::{Album, Artist, FolderEntry, Track};

/// One paginated list returned by Timbre `/api/v1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    /// Items on this page.
    pub items: Vec<T>,
    /// Zero-based offset applied to this page.
    pub offset: usize,
    /// Requested page size ceiling.
    pub limit: usize,
    /// Whether further items exist after this page.
    pub has_more: bool,
    /// Opaque continuation token for the next page, when present.
    pub next_cursor: Option<String>,
}

/// Pagination request parameters (`offset` or `cursor` + `limit`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageQuery {
    /// Zero-based item offset (ignored when `cursor` is `Some`).
    pub offset: Option<usize>,
    /// Maximum items requested (`None` uses server default).
    pub limit: Option<usize>,
    /// Opaque continuation cursor from a previous [`Page::next_cursor`].
    pub cursor: Option<String>,
}

/// Sort orders accepted by `GET /api/v1/albums`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlbumSort {
    /// Alphabetical by album order name.
    Name,
    /// Most recently indexed first.
    Newest,
    /// Ordered by artist name.
    Artist,
    /// Randomized order.
    Random,
    /// Ordered by release year.
    Year,
    /// Filtered by genre.
    Genre,
    /// Starred albums.
    Starred,
    /// Most frequently played albums.
    Frequent,
    /// Most recently played albums.
    Recent,
    /// Highest rated albums.
    Highest,
}

impl AlbumSort {
    /// Canonical lowercase wire query value for `sort=...`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Newest => "newest",
            Self::Artist => "artist",
            Self::Random => "random",
            Self::Year => "year",
            Self::Genre => "genre",
            Self::Starred => "starred",
            Self::Frequent => "frequent",
            Self::Recent => "recent",
            Self::Highest => "highest",
        }
    }
}

/// Query parameters for `GET /api/v1/albums`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlbumListQuery {
    /// Optional sort mode.
    pub sort: Option<AlbumSort>,
    /// Optional genre name filter.
    pub genre: Option<String>,
    /// Optional inclusive starting year.
    pub from_year: Option<u32>,
    /// Optional inclusive ending year.
    pub to_year: Option<u32>,
    /// Optional artist id filter (mutually exclusive with other filters).
    pub artist_id: Option<ArtistId>,
    /// Optional starred filter.
    pub starred: Option<bool>,
    /// Page parameters.
    pub page: PageQuery,
}

/// Album metadata paired with a page of tracks (`GET /api/v1/albums/{id}`).
#[derive(Clone, Debug, PartialEq)]
pub struct AlbumDetail {
    /// Album metadata.
    pub album: Album,
    /// Page of tracks in disc and track order.
    pub tracks: Page<Track>,
}

/// Artist metadata paired with a page of albums (`GET /api/v1/artists/{id}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistDetail {
    /// Artist metadata.
    pub artist: Artist,
    /// Page of credited albums.
    pub albums: Page<Album>,
}

/// Genre summary with album and track counts (`GET /api/v1/genres`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genre {
    /// Display name.
    pub name: String,
    /// Distinct album count.
    pub album_count: u64,
    /// Track count.
    pub track_count: u64,
}

/// Multi-category remote search parameters (`GET /api/v1/search`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// Search query string (`q`).
    pub query: String,
    /// Maximum artist hits requested.
    pub artist_limit: Option<usize>,
    /// Maximum album hits requested.
    pub album_limit: Option<usize>,
    /// Maximum track hits requested.
    pub track_limit: Option<usize>,
    /// Offset into artist hits.
    pub artist_offset: Option<usize>,
    /// Offset into album hits.
    pub album_offset: Option<usize>,
    /// Offset into track hits.
    pub track_offset: Option<usize>,
}

/// Multi-category search response (`GET /api/v1/search`).
#[derive(Clone, Debug, PartialEq)]
pub struct SearchResults {
    /// Matching artists.
    pub artists: Page<Artist>,
    /// Matching albums.
    pub albums: Page<Album>,
    /// Matching tracks.
    pub tracks: Page<Track>,
}

/// Configured server music root (`GET /api/v1/folders`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryRoot {
    /// Opaque root id.
    pub id: String,
    /// Root folder id.
    pub folder_id: FolderId,
    /// Display leaf name.
    pub name: String,
}

/// Scanned folder with visible children (`GET /api/v1/folders/{id}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Opaque folder id.
    pub id: FolderId,
    /// Containing music root id.
    pub root_id: String,
    /// Parent folder id, or `None` at a root.
    pub parent_id: Option<FolderId>,
    /// Directory name.
    pub name: String,
    /// Forward-slash path relative to the music root.
    pub relative_path: String,
    /// Library tree version observed when reading this folder.
    pub version: u64,
    /// Page of direct children.
    pub children: Page<FolderEntry>,
}

/// Conditional folder read outcome (`GET /api/v1/folders/{id}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderFetch {
    /// Tree version matched `if_modified_since` (`304 Not Modified`).
    NotModified,
    /// Folder payload returned (`200 OK`).
    Changed(Folder),
}

/// Catalog entity kind targeted by favorite and rating endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FavoriteKind {
    /// Catalog track.
    Track,
    /// Catalog album.
    Album,
    /// Catalog artist.
    Artist,
}

impl FavoriteKind {
    /// Wire path/JSON label (`"track"`, `"album"`, `"artist"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }

    /// Parse a wire label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            "artist" => Some(Self::Artist),
            _ => None,
        }
    }
}

/// Three-state JSON PATCH field matching Timbre server's `PatchField<T>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PatchField<T> {
    /// Omit the field from the PATCH payload; keep existing server value.
    #[default]
    Unchanged,
    /// Send explicit `null` to clear the field.
    Clear,
    /// Send a replacement value.
    Set(T),
}

/// Request payload for `POST /api/v1/playlists`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistCreate {
    /// Playlist title.
    pub name: String,
    /// Optional description.
    pub comment: Option<String>,
    /// Public visibility flag.
    pub public: bool,
    /// Initial ordered track ids.
    pub track_ids: Vec<TrackId>,
}

/// Request payload for `PATCH /api/v1/playlists/{id}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistUpdate {
    /// New title, when changing it.
    pub name: Option<String>,
    /// Three-state description edit.
    pub comment: PatchField<String>,
    /// New visibility, when changing it.
    pub public: Option<bool>,
    /// Optimistic concurrency guard (`409 playlists.conflict` on mismatch).
    pub expected_updated_at_ms: Option<u64>,
    /// Full replacement track list (mutually exclusive with add/remove).
    pub replace_track_ids: Option<Vec<TrackId>>,
    /// Tracks appended to the end of the playlist.
    pub add_track_ids: Option<Vec<TrackId>>,
    /// Zero-based entry indices removed before appending `add_track_ids`.
    pub remove_indices: Option<Vec<usize>>,
}

/// Request payload for `POST /api/v1/activity/now-playing`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlayingReport {
    /// Active track id.
    pub track_id: TrackId,
    /// Optional current playback offset in milliseconds.
    pub position_ms: Option<u64>,
    /// Optional client label override.
    pub client: Option<String>,
}

/// Request payload for `POST /api/v1/activity/scrobble`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrobbleReport {
    /// Completed track id.
    pub track_id: TrackId,
    /// Optional playback completion timestamp in Unix milliseconds.
    pub played_at_ms: Option<u64>,
    /// Optional idempotency key (`1..=64` printable ASCII bytes).
    pub op_id: Option<String>,
    /// Optional client label override.
    pub client: Option<String>,
}

/// Request payload for `PUT /api/v1/play-queue`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavePlayQueue {
    /// Ordered track ids (empty clears the queue).
    pub track_ids: Vec<TrackId>,
    /// Zero-based active track index.
    pub current_index: Option<usize>,
    /// Playhead position in milliseconds.
    pub position_ms: u64,
    /// Optional client label override.
    pub client: Option<String>,
}

/// Request payload for `PUT /api/v1/bookmarks/{track_id}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveBookmark {
    /// Playhead offset in milliseconds.
    pub position_ms: u64,
    /// Optional user note.
    pub comment: Option<String>,
}
