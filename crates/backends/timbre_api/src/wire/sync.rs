//! Wire DTOs and domain conversions for `GET /api/v1/sync`.

use super::activity::{
    BookmarkWire, PlayQueueWire, PlaylistSummaryWire, convert_bookmark, convert_play_queue,
    convert_playlist_summary,
};
use super::catalog::{
    AlbumWire, ArtistWire, TrackWire, convert_album, convert_artist, convert_track,
};
use crate::events::invalid_response;
use serde::Deserialize;
use timbre_client_kernel::{
    ActivitySyncPage, ActivityTombstone, ActivityTombstoneKind, CatalogEntityKind, CatalogSyncPage,
    CatalogTombstone, Fallible, FavoriteKind, PlaylistId, PlaylistSyncPage, PlaylistTombstone,
    SyncCursor, SyncResponse, SyncedFavorite, SyncedRating, TrackId, TrackPlayStats,
};

#[derive(Deserialize)]
pub(crate) struct CatalogTombstoneWire {
    pub(crate) seq: u64,
    pub(crate) kind: String,
    pub(crate) id: String,
}

#[derive(Deserialize)]
pub(crate) struct CatalogSyncWire {
    pub(crate) latest_seq: u64,
    pub(crate) next_cursor: String,
    pub(crate) has_more: bool,
    pub(crate) reset_required: bool,
    pub(crate) artists: Vec<ArtistWire>,
    pub(crate) albums: Vec<AlbumWire>,
    pub(crate) tracks: Vec<TrackWire>,
    pub(crate) tombstones: Vec<CatalogTombstoneWire>,
}

#[derive(Deserialize)]
pub(crate) struct PlaylistTombstoneWire {
    pub(crate) seq: u64,
    pub(crate) id: String,
}

#[derive(Deserialize)]
pub(crate) struct PlaylistSyncWire {
    pub(crate) latest_seq: u64,
    pub(crate) next_cursor: String,
    pub(crate) has_more: bool,
    pub(crate) reset_required: bool,
    pub(crate) playlists: Vec<PlaylistSummaryWire>,
    pub(crate) tombstones: Vec<PlaylistTombstoneWire>,
}

#[derive(Deserialize)]
pub(crate) struct SyncedStarWire {
    pub(crate) kind: String,
    pub(crate) id: String,
    pub(crate) starred_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct SyncedRatingWire {
    pub(crate) kind: String,
    pub(crate) id: String,
    pub(crate) rating: u8,
    pub(crate) updated_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct TrackStatsWire {
    pub(crate) track_id: String,
    pub(crate) play_count: u64,
    pub(crate) last_played_at_ms: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct ActivityTombstoneWire {
    pub(crate) seq: u64,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) entity_kind: Option<String>,
    pub(crate) id: String,
}

#[derive(Deserialize)]
pub(crate) struct ActivitySyncWire {
    pub(crate) latest_seq: u64,
    pub(crate) next_cursor: String,
    pub(crate) has_more: bool,
    pub(crate) reset_required: bool,
    pub(crate) stars: Vec<SyncedStarWire>,
    pub(crate) ratings: Vec<SyncedRatingWire>,
    pub(crate) track_plays: Vec<TrackStatsWire>,
    pub(crate) bookmarks: Vec<BookmarkWire>,
    pub(crate) play_queue: Option<PlayQueueWire>,
    pub(crate) tombstones: Vec<ActivityTombstoneWire>,
}

#[derive(Deserialize)]
pub(crate) struct SyncResponseWire {
    #[serde(default)]
    pub(crate) catalog: Option<CatalogSyncWire>,
    #[serde(default)]
    pub(crate) playlists: Option<PlaylistSyncWire>,
    #[serde(default)]
    pub(crate) activity: Option<ActivitySyncWire>,
}

pub(crate) fn convert_sync_response(wire: SyncResponseWire) -> Fallible<SyncResponse> {
    Ok(SyncResponse {
        catalog: wire.catalog.map(convert_catalog_sync).transpose()?,
        playlists: wire.playlists.map(convert_playlists_sync).transpose()?,
        activity: wire.activity.map(convert_activity_sync).transpose()?,
    })
}

fn convert_catalog_sync(wire: CatalogSyncWire) -> Fallible<CatalogSyncPage> {
    let next_cursor = SyncCursor::parse(&wire.next_cursor)
        .ok_or_else(|| invalid_response(format!("invalid catalog cursor {}", wire.next_cursor)))?;
    let mut artists = Vec::with_capacity(wire.artists.len());
    for a in wire.artists {
        artists.push(convert_artist(a)?);
    }
    let mut albums = Vec::with_capacity(wire.albums.len());
    for al in wire.albums {
        albums.push(convert_album(al)?);
    }
    let mut tracks = Vec::with_capacity(wire.tracks.len());
    for tr in wire.tracks {
        tracks.push(convert_track(tr)?);
    }
    let mut tombstones = Vec::with_capacity(wire.tombstones.len());
    for t in wire.tombstones {
        let kind = match t.kind.as_str() {
            "artist" => CatalogEntityKind::Artist,
            "album" => CatalogEntityKind::Album,
            "track" => CatalogEntityKind::Track,
            other => {
                return Err(invalid_response(format!(
                    "unknown catalog tombstone {other}"
                )));
            }
        };
        tombstones.push(CatalogTombstone {
            seq: t.seq,
            kind,
            id: t.id,
        });
    }
    Ok(CatalogSyncPage {
        latest_seq: wire.latest_seq,
        next_cursor,
        has_more: wire.has_more,
        reset_required: wire.reset_required,
        artists,
        albums,
        tracks,
        tombstones,
    })
}

fn convert_playlists_sync(wire: PlaylistSyncWire) -> Fallible<PlaylistSyncPage> {
    let next_cursor = SyncCursor::parse(&wire.next_cursor)
        .ok_or_else(|| invalid_response(format!("invalid playlist cursor {}", wire.next_cursor)))?;
    let mut playlists = Vec::with_capacity(wire.playlists.len());
    for pl in wire.playlists {
        playlists.push(convert_playlist_summary(pl)?);
    }
    let mut tombstones = Vec::with_capacity(wire.tombstones.len());
    for t in wire.tombstones {
        tombstones.push(PlaylistTombstone {
            seq: t.seq,
            id: PlaylistId::new(t.id)
                .map_err(|_| invalid_response("invalid playlist tombstone id"))?,
        });
    }
    Ok(PlaylistSyncPage {
        latest_seq: wire.latest_seq,
        next_cursor,
        has_more: wire.has_more,
        reset_required: wire.reset_required,
        playlists,
        tombstones,
    })
}

fn convert_activity_sync(wire: ActivitySyncWire) -> Fallible<ActivitySyncPage> {
    let next_cursor = SyncCursor::parse(&wire.next_cursor)
        .ok_or_else(|| invalid_response(format!("invalid activity cursor {}", wire.next_cursor)))?;
    let mut stars = Vec::with_capacity(wire.stars.len());
    for s in wire.stars {
        let kind = FavoriteKind::parse(&s.kind)
            .ok_or_else(|| invalid_response(format!("unknown star kind {}", s.kind)))?;
        stars.push(SyncedFavorite {
            kind,
            id: s.id,
            starred_at_ms: s.starred_at_ms,
        });
    }
    let mut ratings = Vec::with_capacity(wire.ratings.len());
    for r in wire.ratings {
        let kind = FavoriteKind::parse(&r.kind)
            .ok_or_else(|| invalid_response(format!("unknown rating kind {}", r.kind)))?;
        ratings.push(SyncedRating {
            kind,
            id: r.id,
            rating: r.rating,
            updated_at_ms: r.updated_at_ms,
        });
    }
    let mut track_plays = Vec::with_capacity(wire.track_plays.len());
    for tp in wire.track_plays {
        track_plays.push(TrackPlayStats {
            track_id: TrackId::new(tp.track_id)
                .map_err(|_| invalid_response("invalid track_plays track_id"))?,
            play_count: tp.play_count,
            last_played_at_ms: tp.last_played_at_ms,
        });
    }
    let mut bookmarks = Vec::with_capacity(wire.bookmarks.len());
    for bm in wire.bookmarks {
        bookmarks.push(convert_bookmark(bm)?);
    }
    let mut tombstones = Vec::with_capacity(wire.tombstones.len());
    for t in wire.tombstones {
        let kind = match t.kind.as_str() {
            "star" => {
                let ek = t
                    .entity_kind
                    .as_deref()
                    .and_then(FavoriteKind::parse)
                    .ok_or_else(|| invalid_response("star tombstone missing entity_kind"))?;
                ActivityTombstoneKind::Star(ek)
            }
            "rating" => {
                let ek = t
                    .entity_kind
                    .as_deref()
                    .and_then(FavoriteKind::parse)
                    .ok_or_else(|| invalid_response("rating tombstone missing entity_kind"))?;
                ActivityTombstoneKind::Rating(ek)
            }
            "bookmark" => ActivityTombstoneKind::Bookmark,
            "play_queue" => ActivityTombstoneKind::PlayQueue,
            other => {
                return Err(invalid_response(format!(
                    "unknown activity tombstone {other}"
                )));
            }
        };
        tombstones.push(ActivityTombstone {
            seq: t.seq,
            kind,
            id: t.id,
        });
    }
    Ok(ActivitySyncPage {
        latest_seq: wire.latest_seq,
        next_cursor,
        has_more: wire.has_more,
        reset_required: wire.reset_required,
        stars,
        ratings,
        track_plays,
        bookmarks,
        play_queue: wire.play_queue.map(convert_play_queue).transpose()?,
        tombstones,
    })
}
