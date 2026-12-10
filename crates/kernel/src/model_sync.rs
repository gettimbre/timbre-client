//! Delta sync domain models (`catalog`, `playlists`, `activity`, `entities`).

use crate::ids::{PlaylistId, TrackId};
use crate::model::{Album, Artist, Bookmark, PlayQueue, PlaylistSummary, Track};
use crate::model_browse::FavoriteKind;
use crate::model_federation::EntitySyncPage;
pub use crate::model_outbox::{
    DeadLetterEntry, DownloadJob, DownloadStatus, OfflineBundleMeta, OutboxOp, OutboxOpKind,
    OutboxSnapshot, OutboxTargetKind,
};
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
    /// Per-user canonical federated remote entities, tombstones, and aliases.
    Entities,
}

impl SyncDomain {
    /// Stable lowercase persistence key for `sync_state.domain`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Playlists => "playlists",
            Self::Activity => "activity",
            Self::Entities => "entities",
        }
    }

    /// Parse a persisted domain name.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "catalog" => Some(Self::Catalog),
            "playlists" => Some(Self::Playlists),
            "activity" => Some(Self::Activity),
            "entities" => Some(Self::Entities),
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
    /// Cursor for federated entities sync (`None` omits `entities_since`).
    pub entities_since: Option<SyncCursor>,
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
    /// Federated entities delta page, when returned.
    pub entities: Option<EntitySyncPage>,
}
