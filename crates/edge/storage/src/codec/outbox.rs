//! JSON codecs for persisted `OutboxOp` and `DeadLetterEntry` rows.

use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    DeadLetterEntry, Fallible, OutboxOp, OutboxOpKind, OutboxTargetKind, PlaylistId, TrackId,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OutboxTargetDoc {
    Track,
    Album,
    Artist,
}

impl From<OutboxTargetKind> for OutboxTargetDoc {
    fn from(kind: OutboxTargetKind) -> Self {
        match kind {
            OutboxTargetKind::Track => Self::Track,
            OutboxTargetKind::Album => Self::Album,
            OutboxTargetKind::Artist => Self::Artist,
        }
    }
}

impl From<OutboxTargetDoc> for OutboxTargetKind {
    fn from(doc: OutboxTargetDoc) -> Self {
        match doc {
            OutboxTargetDoc::Track => Self::Track,
            OutboxTargetDoc::Album => Self::Album,
            OutboxTargetDoc::Artist => Self::Artist,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum OutboxOpKindDoc {
    SetFavorite {
        target: OutboxTargetDoc,
        id: String,
        starred: bool,
    },
    SetRating {
        target: OutboxTargetDoc,
        id: String,
        rating: Option<u8>,
    },
    Scrobble {
        track_id: String,
        played_at_ms: u64,
        op_id: String,
    },
    UpdatePlaylist {
        playlist_id: String,
        #[serde(default)]
        expected_updated_at_ms: Option<u64>,
        #[serde(default)]
        replace_track_ids: Option<Vec<String>>,
        #[serde(default)]
        add_track_ids: Option<Vec<String>>,
        #[serde(default)]
        remove_indices: Option<Vec<usize>>,
    },
}

#[derive(Serialize, Deserialize)]
struct OutboxOpDoc {
    seq: u64,
    #[serde(default)]
    attempts: u32,
    op: OutboxOpKindDoc,
}

#[derive(Serialize, Deserialize)]
struct DeadLetterDoc {
    op: OutboxOpDoc,
    #[serde(default)]
    reason: String,
}

fn to_outbox_doc(op: &OutboxOp) -> OutboxOpDoc {
    let kind = match &op.kind {
        OutboxOpKind::SetFavorite { kind, id, starred } => OutboxOpKindDoc::SetFavorite {
            target: (*kind).into(),
            id: id.clone(),
            starred: *starred,
        },
        OutboxOpKind::SetRating { kind, id, rating } => OutboxOpKindDoc::SetRating {
            target: (*kind).into(),
            id: id.clone(),
            rating: *rating,
        },
        OutboxOpKind::Scrobble {
            track_id,
            played_at_ms,
            op_id,
        } => OutboxOpKindDoc::Scrobble {
            track_id: track_id.as_str().to_owned(),
            played_at_ms: *played_at_ms,
            op_id: op_id.clone(),
        },
        OutboxOpKind::UpdatePlaylist {
            playlist_id,
            expected_updated_at_ms,
            replace_track_ids,
            add_track_ids,
            remove_indices,
        } => OutboxOpKindDoc::UpdatePlaylist {
            playlist_id: playlist_id.as_str().to_owned(),
            expected_updated_at_ms: *expected_updated_at_ms,
            replace_track_ids: replace_track_ids
                .as_ref()
                .map(|v| v.iter().map(|id| id.as_str().to_owned()).collect()),
            add_track_ids: add_track_ids
                .as_ref()
                .map(|v| v.iter().map(|id| id.as_str().to_owned()).collect()),
            remove_indices: remove_indices.clone(),
        },
    };
    OutboxOpDoc {
        seq: op.seq,
        attempts: op.attempts,
        op: kind,
    }
}

fn from_outbox_doc(doc: OutboxOpDoc) -> Fallible<OutboxOp> {
    let kind = match doc.op {
        OutboxOpKindDoc::SetFavorite {
            target,
            id,
            starred,
        } => OutboxOpKind::SetFavorite {
            kind: target.into(),
            id,
            starred,
        },
        OutboxOpKindDoc::SetRating { target, id, rating } => OutboxOpKind::SetRating {
            kind: target.into(),
            id,
            rating,
        },
        OutboxOpKindDoc::Scrobble {
            track_id,
            played_at_ms,
            op_id,
        } => OutboxOpKind::Scrobble {
            track_id: TrackId::new(track_id).map_err(|_| corrupt_err("invalid outbox track id"))?,
            played_at_ms,
            op_id,
        },
        OutboxOpKindDoc::UpdatePlaylist {
            playlist_id,
            expected_updated_at_ms,
            replace_track_ids,
            add_track_ids,
            remove_indices,
        } => OutboxOpKind::UpdatePlaylist {
            playlist_id: PlaylistId::new(playlist_id)
                .map_err(|_| corrupt_err("invalid outbox playlist id"))?,
            expected_updated_at_ms,
            replace_track_ids: decode_opt_tracks(replace_track_ids)?,
            add_track_ids: decode_opt_tracks(add_track_ids)?,
            remove_indices,
        },
    };
    Ok(OutboxOp {
        seq: doc.seq,
        kind,
        attempts: doc.attempts,
    })
}

fn decode_opt_tracks(raw: Option<Vec<String>>) -> Fallible<Option<Vec<TrackId>>> {
    let Some(list) = raw else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(list.len());
    for id in list {
        out.push(TrackId::new(id).map_err(|_| corrupt_err("invalid outbox track id"))?);
    }
    Ok(Some(out))
}

pub(crate) fn encode_outbox_op(op: &OutboxOp) -> Fallible<String> {
    to_json(&to_outbox_doc(op))
}

pub(crate) fn decode_outbox_op(raw: &str) -> Fallible<OutboxOp> {
    from_outbox_doc(from_json(raw)?)
}

pub(crate) fn encode_dead_letter(entry: &DeadLetterEntry) -> Fallible<String> {
    to_json(&DeadLetterDoc {
        op: to_outbox_doc(&entry.op),
        reason: entry.reason.clone(),
    })
}

pub(crate) fn decode_dead_letter(raw: &str) -> Fallible<DeadLetterEntry> {
    let doc: DeadLetterDoc = from_json(raw)?;
    Ok(DeadLetterEntry {
        op: from_outbox_doc(doc.op)?,
        reason: doc.reason,
    })
}
