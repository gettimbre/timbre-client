//! Wire DTOs for activity, play queue, bookmarks, and playlists.

use super::PageWire;
use crate::events::invalid_response;
use serde::{Deserialize, Serialize, Serializer};
use timbre_client_kernel::{
    Bookmark, Fallible, NowPlayingReport, PatchField, PlayQueue, PlaylistCreate, PlaylistId,
    PlaylistSummary, PlaylistUpdate, SaveBookmark, SavePlayQueue, ScrobbleReport, TrackId,
};

#[derive(Deserialize)]
pub(crate) struct PlaylistSummaryWire {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) comment: Option<String>,
    pub(crate) owner: String,
    pub(crate) public: bool,
    pub(crate) song_count: u64,
    pub(crate) duration_ms: u64,
    pub(crate) created_at_ms: u64,
    pub(crate) updated_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct PlaylistDetailWire {
    pub(crate) playlist: PlaylistSummaryWire,
    pub(crate) track_ids: PageWire<String>,
}

#[derive(Deserialize)]
pub(crate) struct PlayQueueWire {
    pub(crate) track_ids: Vec<String>,
    pub(crate) current_index: Option<usize>,
    pub(crate) position_ms: u64,
    pub(crate) changed_by: String,
    pub(crate) changed_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct PlayQueueResponseWire {
    pub(crate) queue: Option<PlayQueueWire>,
}

#[derive(Deserialize)]
pub(crate) struct BookmarkWire {
    pub(crate) track_id: String,
    pub(crate) position_ms: u64,
    pub(crate) comment: Option<String>,
    pub(crate) created_at_ms: u64,
    pub(crate) updated_at_ms: u64,
}

#[derive(Serialize)]
pub(crate) struct NowPlayingRequestWire<'a> {
    pub(crate) track_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) position_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client: Option<&'a str>,
}

impl<'a> From<&'a NowPlayingReport> for NowPlayingRequestWire<'a> {
    fn from(r: &'a NowPlayingReport) -> Self {
        Self {
            track_id: r.track_id.as_str(),
            position_ms: r.position_ms,
            client: r.client.as_deref(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ScrobbleRequestWire<'a> {
    pub(crate) track_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) played_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) op_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client: Option<&'a str>,
}

impl<'a> From<&'a ScrobbleReport> for ScrobbleRequestWire<'a> {
    fn from(r: &'a ScrobbleReport) -> Self {
        Self {
            track_id: r.track_id.as_str(),
            played_at_ms: r.played_at_ms,
            op_id: r.op_id.as_deref(),
            client: r.client.as_deref(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct SetRatingRequestWire {
    pub(crate) rating: u8,
}

#[derive(Serialize)]
pub(crate) struct SavePlayQueueRequestWire<'a> {
    pub(crate) track_ids: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) current_index: Option<usize>,
    pub(crate) position_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client: Option<&'a str>,
}

impl<'a> From<&'a SavePlayQueue> for SavePlayQueueRequestWire<'a> {
    fn from(q: &'a SavePlayQueue) -> Self {
        Self {
            track_ids: q.track_ids.iter().map(TrackId::as_str).collect(),
            current_index: q.current_index,
            position_ms: q.position_ms,
            client: q.client.as_deref(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct SaveBookmarkRequestWire<'a> {
    pub(crate) position_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) comment: Option<&'a str>,
}

impl<'a> From<&'a SaveBookmark> for SaveBookmarkRequestWire<'a> {
    fn from(b: &'a SaveBookmark) -> Self {
        Self {
            position_ms: b.position_ms,
            comment: b.comment.as_deref(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct CreatePlaylistRequestWire<'a> {
    pub(crate) name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) comment: Option<&'a str>,
    pub(crate) public: bool,
    pub(crate) track_ids: Vec<&'a str>,
}

impl<'a> From<&'a PlaylistCreate> for CreatePlaylistRequestWire<'a> {
    fn from(c: &'a PlaylistCreate) -> Self {
        Self {
            name: &c.name,
            comment: c.comment.as_deref(),
            public: c.public,
            track_ids: c.track_ids.iter().map(TrackId::as_str).collect(),
        }
    }
}

pub(crate) struct PatchCommentWire<'a>(&'a PatchField<String>);

impl PatchCommentWire<'_> {
    fn is_unchanged(&self) -> bool {
        matches!(self.0, PatchField::Unchanged)
    }
}

impl Serialize for PatchCommentWire<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            PatchField::Unchanged | PatchField::Clear => serializer.serialize_none(),
            PatchField::Set(text) => serializer.serialize_some(text),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct UpdatePlaylistRequestWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<&'a str>,
    #[serde(skip_serializing_if = "PatchCommentWire::is_unchanged")]
    pub(crate) comment: PatchCommentWire<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) public: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) replace_track_ids: Option<Vec<&'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) add_track_ids: Option<Vec<&'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) remove_indices: Option<&'a [usize]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected_updated_at_ms: Option<u64>,
}

impl<'a> From<&'a PlaylistUpdate> for UpdatePlaylistRequestWire<'a> {
    fn from(u: &'a PlaylistUpdate) -> Self {
        Self {
            name: u.name.as_deref(),
            comment: PatchCommentWire(&u.comment),
            public: u.public,
            replace_track_ids: u
                .replace_track_ids
                .as_ref()
                .map(|list| list.iter().map(TrackId::as_str).collect()),
            add_track_ids: u
                .add_track_ids
                .as_ref()
                .map(|list| list.iter().map(TrackId::as_str).collect()),
            remove_indices: u.remove_indices.as_deref(),
            expected_updated_at_ms: u.expected_updated_at_ms,
        }
    }
}

pub(crate) fn convert_playlist_summary(wire: PlaylistSummaryWire) -> Fallible<PlaylistSummary> {
    Ok(PlaylistSummary {
        id: PlaylistId::new(wire.id).map_err(|_| invalid_response("invalid playlist id"))?,
        name: wire.name,
        comment: wire.comment,
        owner: wire.owner,
        public: wire.public,
        song_count: wire.song_count,
        duration_ms: wire.duration_ms,
        created_at_ms: wire.created_at_ms,
        updated_at_ms: wire.updated_at_ms,
    })
}

pub(crate) fn convert_play_queue(wire: PlayQueueWire) -> Fallible<PlayQueue> {
    let mut track_ids = Vec::with_capacity(wire.track_ids.len());
    for raw in wire.track_ids {
        track_ids.push(TrackId::new(raw).map_err(|_| invalid_response("invalid queue track_id"))?);
    }
    Ok(PlayQueue {
        track_ids,
        current_index: wire.current_index,
        position_ms: wire.position_ms,
        changed_by: wire.changed_by,
        changed_at_ms: wire.changed_at_ms,
    })
}

pub(crate) fn convert_bookmark(wire: BookmarkWire) -> Fallible<Bookmark> {
    Ok(Bookmark {
        track_id: TrackId::new(wire.track_id)
            .map_err(|_| invalid_response("invalid bookmark track_id"))?,
        position_ms: wire.position_ms,
        comment: wire.comment,
        created_at_ms: wire.created_at_ms,
        updated_at_ms: wire.updated_at_ms,
    })
}
