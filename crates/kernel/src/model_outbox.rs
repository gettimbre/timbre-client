//! Offline bundle, resumable download job, and durable mutation outbox models.

use crate::ids::{ArtId, PlaylistId, TrackId};
use crate::model::LyricsTrack;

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
    /// Dead-lettered operations removed after `404`, `409`, or permanent rejection.
    pub dead_letter: Vec<DeadLetterEntry>,
}
