//! Delta sync, offline bundle, download job, and outbox persistence models.

use crate::ids::{ArtId, PlaylistId, TrackId};
use crate::model::{Album, Artist, Bookmark, LyricsTrack, PlayQueue, PlaylistSummary, Track};
use crate::model_browse::FavoriteKind;
use crate::sync::SyncCursor;

/// Independent sync domain served by `GET /api/v1/sync`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyncDomain {
    /// Artists, albums, tracks, and catalog tombstones.
    Catalog,
    /// Visible playlist summaries and playlist tombstones.
    Playlists,
    /// Stars, ratings, track play stats, bookmarks, play queue, and activity tombstones.
    Activity,
}

impl SyncDomain {
    /// Stable lowercase persistence key for `sync_state.domain`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Playlists => "playlists",
            Self::Activity => "activity",
        }
    }

    /// Parse a persisted domain name.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "catalog" => Some(Self::Catalog),
            "playlists" => Some(Self::Playlists),
            "activity" => Some(Self::Activity),
            _ => None,
        }
    }
}

/// Multi-domain request passed to `GET /api/v1/sync`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncRequest {
    /// Cursor for catalog sync (`None` omits `catalog_since`).
    pub catalog_since: Option<SyncCursor>,
    /// Cursor for playlist sync (`None` omits `playlists_since`).
    pub playlists_since: Option<SyncCursor>,
    /// Cursor for activity sync (`None` omits `activity_since`).
    pub activity_since: Option<SyncCursor>,
    /// Maximum items requested per domain page (`1..=max_page_limit`).
    pub limit: usize,
}

/// Entity kind carried by a catalog tombstone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CatalogEntityKind {
    /// Removed artist.
    Artist,
    /// Removed album.
    Album,
    /// Removed track.
    Track,
}

/// Deleted catalog entity reported in a catalog delta page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogTombstone {
    /// Monotonic catalog sequence number at deletion.
    pub seq: u64,
    /// Deleted entity kind.
    pub kind: CatalogEntityKind,
    /// Opaque id of the deleted entity.
    pub id: String,
}

/// One keyset-paginated catalog sync page.
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogSyncPage {
    /// Highest committed catalog sequence number in this snapshot.
    pub latest_seq: u64,
    /// Cursor to pass as `catalog_since` on the next call.
    pub next_cursor: SyncCursor,
    /// Whether further catalog pages remain.
    pub has_more: bool,
    /// `true` when the client must wipe local catalog state and restart from `0`.
    pub reset_required: bool,
    /// Created or updated artists.
    pub artists: Vec<Artist>,
    /// Created or updated albums.
    pub albums: Vec<Album>,
    /// Created or updated tracks.
    pub tracks: Vec<Track>,
    /// Deleted catalog entities.
    pub tombstones: Vec<CatalogTombstone>,
}

/// Deleted or hidden playlist reported in a playlist delta page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistTombstone {
    /// Monotonic playlist sequence number at deletion.
    pub seq: u64,
    /// Opaque playlist id removed from the user's view.
    pub id: PlaylistId,
}

/// One keyset-paginated playlist sync page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistSyncPage {
    /// Highest committed playlist sequence number in this snapshot.
    pub latest_seq: u64,
    /// Cursor to pass as `playlists_since` on the next call.
    pub next_cursor: SyncCursor,
    /// Whether further playlist pages remain.
    pub has_more: bool,
    /// `true` when the client must wipe local playlist state and restart from `0`.
    pub reset_required: bool,
    /// Created or updated playlist summaries.
    pub playlists: Vec<PlaylistSummary>,
    /// Deleted or hidden playlists.
    pub tombstones: Vec<PlaylistTombstone>,
}

/// One starred entity returned by activity sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedFavorite {
    /// Catalog entity kind.
    pub kind: FavoriteKind,
    /// Opaque catalog entity id.
    pub id: String,
    /// Starred timestamp in Unix milliseconds.
    pub starred_at_ms: u64,
}

/// One per-user rating returned by activity sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedRating {
    /// Catalog entity kind.
    pub kind: FavoriteKind,
    /// Opaque catalog entity id.
    pub id: String,
    /// Rating value (`1..=5`).
    pub rating: u8,
    /// Last-updated timestamp in Unix milliseconds.
    pub updated_at_ms: u64,
}

/// Per-track play count and recency returned by activity sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackPlayStats {
    /// Target track id.
    pub track_id: TrackId,
    /// Total completed play count.
    pub play_count: u64,
    /// Most recent play timestamp in Unix milliseconds, when known.
    pub last_played_at_ms: Option<u64>,
}

/// Deleted activity record kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActivityTombstoneKind {
    /// Removed star on a catalog entity.
    Star(FavoriteKind),
    /// Removed rating on a catalog entity.
    Rating(FavoriteKind),
    /// Removed bookmark on a track.
    Bookmark,
    /// Cleared cross-device play queue.
    PlayQueue,
}

/// Deleted activity record reported in an activity delta page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityTombstone {
    /// Per-user activity sequence number at deletion.
    pub seq: u64,
    /// Removed record kind.
    pub kind: ActivityTombstoneKind,
    /// Opaque target entity id (empty for [`ActivityTombstoneKind::PlayQueue`]).
    pub id: String,
}

/// One keyset-paginated activity sync page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivitySyncPage {
    /// Highest committed per-user activity sequence number in this snapshot.
    pub latest_seq: u64,
    /// Cursor to pass as `activity_since` on the next call.
    pub next_cursor: SyncCursor,
    /// Whether further activity pages remain.
    pub has_more: bool,
    /// `true` when the client must wipe local activity state and restart from `0`.
    pub reset_required: bool,
    /// Added favorites.
    pub stars: Vec<SyncedFavorite>,
    /// Set or updated ratings.
    pub ratings: Vec<SyncedRating>,
    /// Updated track play statistics.
    pub track_plays: Vec<TrackPlayStats>,
    /// Created or updated bookmarks.
    pub bookmarks: Vec<Bookmark>,
    /// Updated cross-device play queue, when changed after cursor.
    pub play_queue: Option<PlayQueue>,
    /// Removed activity records.
    pub tombstones: Vec<ActivityTombstone>,
}

/// Combined delta sync response from `GET /api/v1/sync`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncResponse {
    /// Catalog delta page, when returned.
    pub catalog: Option<CatalogSyncPage>,
    /// Playlist delta page, when returned.
    pub playlists: Option<PlaylistSyncPage>,
    /// Activity delta page, when returned.
    pub activity: Option<ActivitySyncPage>,
}

/// Lifecycle state of a resumable offline download job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DownloadStatus {
    /// Scheduled and not yet started.
    Queued,
    /// Actively fetching byte ranges into a partial file.
    Downloading,
    /// Committed atomically to `offline_tracks`.
    Completed,
    /// Terminated with an error awaiting retry or cleanup.
    Failed,
}

impl DownloadStatus {
    /// Wire/SQLite lowercase label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Downloading => "downloading",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    /// Parse a stored status label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "queued" => Some(Self::Queued),
            "downloading" => Some(Self::Downloading),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Persisted resumable offline track download state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadJob {
    /// Unique job identifier (also used for the temporary `.part` file).
    pub id: String,
    /// Target track id.
    pub track_id: TrackId,
    /// Current download status.
    pub status: DownloadStatus,
    /// Number of contiguous bytes flushed to `temp_file`.
    pub bytes_done: u64,
    /// Total expected audio byte length, when known.
    pub total_bytes: Option<u64>,
    /// Server `ETag` passed via `If-Range` when resuming.
    pub etag: Option<String>,
    /// Server catalog track `validator` captured when starting the download.
    pub validator: Option<String>,
    /// Relative temp filename inside the server profile's `blobs/` directory.
    pub temp_file: String,
    /// Last update timestamp in Unix milliseconds.
    pub updated_at_ms: u64,
}

/// Committed offline track bundle metadata stored in `offline_tracks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfflineBundleMeta {
    /// Target track id.
    pub track_id: TrackId,
    /// Lowercase SHA-256 hex digest identifying `blobs/<sha256>.blob`.
    pub blob_sha256: String,
    /// Verified audio blob byte length.
    pub bytes: u64,
    /// Server track `validator` captured when the bundle was committed.
    pub validator: Option<String>,
    /// Optional artwork id pinned alongside this track.
    pub artwork_id: Option<ArtId>,
    /// Cached synced/unsynced lyrics tracks bundled with the download.
    pub lyrics: Vec<LyricsTrack>,
    /// `true` when catalog sync observed a newer `validator` or deleted track.
    pub stale: bool,
    /// Commit timestamp in Unix milliseconds.
    pub committed_at_ms: u64,
}

/// Catalog entity kind targeted by queued offline favorite or rating mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutboxTargetKind {
    /// Track target.
    Track,
    /// Album target.
    Album,
    /// Artist target.
    Artist,
}

/// Offline mutation payload queued for replay once connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxOpKind {
    /// Star or unstar a track, album, or artist.
    SetFavorite {
        /// Entity kind.
        kind: OutboxTargetKind,
        /// Target opaque id.
        id: String,
        /// Desired starred state.
        starred: bool,
    },
    /// Set (`Some(1..=5)`) or clear (`None`) a user rating.
    SetRating {
        /// Entity kind.
        kind: OutboxTargetKind,
        /// Target opaque id.
        id: String,
        /// Rating value (`1..=5`), or `None` to clear.
        rating: Option<u8>,
    },
    /// Completed playback scrobble carrying a unique printable ASCII `op_id`.
    Scrobble {
        /// Played track id.
        track_id: TrackId,
        /// Completion timestamp in Unix milliseconds.
        played_at_ms: u64,
        /// Client-generated idempotency key (`1..=64` printable ASCII).
        op_id: String,
    },
    /// Optimistically guarded playlist mutation.
    UpdatePlaylist {
        /// Target playlist id.
        playlist_id: PlaylistId,
        /// Expected server `updated_at_ms` token (`409 playlists.conflict` on mismatch).
        expected_updated_at_ms: Option<u64>,
        /// Full replacement track list (mutually exclusive with add/remove).
        replace_track_ids: Option<Vec<TrackId>>,
        /// Tracks to append.
        add_track_ids: Option<Vec<TrackId>>,
        /// Entry indices to remove before appending.
        remove_indices: Option<Vec<usize>>,
    },
}

/// One queued offline mutation with retry metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxOp {
    /// Monotonic local sequence number.
    pub seq: u64,
    /// Mutation payload.
    pub kind: OutboxOpKind,
    /// Number of failed delivery attempts so far.
    pub attempts: u32,
}

/// Permanently rejected mutation moved out of the head-of-line queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadLetterEntry {
    /// Original operation that could not be applied remotely.
    pub op: OutboxOp,
    /// Human-readable rejection reason (for logs or diagnostics).
    pub reason: String,
}

/// Serializable outbox state persisted across restarts per server profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboxSnapshot {
    /// Next sequence number to assign on enqueue.
    pub next_seq: u64,
    /// Pending operations in FIFO order.
    pub pending: Vec<OutboxOp>,
    /// Dead-lettered operations removed after `404` or `409`.
    pub dead_letter: Vec<DeadLetterEntry>,
}
