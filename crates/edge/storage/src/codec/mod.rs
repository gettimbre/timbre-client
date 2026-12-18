//! JSON payload codecs for local mirror records, lyrics, play queues, and outbox ops.

pub(crate) mod catalog;
pub(crate) mod federation;
pub(crate) mod outbox;
pub(crate) mod provider_item;
pub(crate) mod track;

use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use timbre_client_kernel::{
    Fallible, LyricsLine, LyricsTrack, PlayQueue, PlaylistId, PlaylistSummary, TrackId, WordCue,
};

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(nibble(byte >> 4));
        out.push(nibble(byte & 0x0f));
    }
    out
}

fn nibble(v: u8) -> char {
    match v {
        0..=9 => char::from(b'0' + v),
        10..=15 => char::from(b'a' + (v - 10)),
        _ => '0',
    }
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Fallible<String> {
    serde_json::to_string(value).map_err(|err| corrupt_err(err.to_string()))
}

pub(crate) fn from_json<T: serde::de::DeserializeOwned>(raw: &str) -> Fallible<T> {
    serde_json::from_str(raw).map_err(|err| corrupt_err(err.to_string()))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct PlaylistSummaryDoc {
    id: String,
    name: String,
    comment: Option<String>,
    owner: String,
    public: bool,
    song_count: u64,
    duration_ms: u64,
    created_at_ms: u64,
    updated_at_ms: u64,
}

pub(crate) fn encode_playlist_summary(summary: &PlaylistSummary) -> Fallible<String> {
    to_json(&PlaylistSummaryDoc {
        id: summary.id.as_str().to_owned(),
        name: summary.name.clone(),
        comment: summary.comment.clone(),
        owner: summary.owner.clone(),
        public: summary.public,
        song_count: summary.song_count,
        duration_ms: summary.duration_ms,
        created_at_ms: summary.created_at_ms,
        updated_at_ms: summary.updated_at_ms,
    })
}

pub(crate) fn decode_playlist_summary(raw: &str) -> Fallible<PlaylistSummary> {
    let doc: PlaylistSummaryDoc = from_json(raw)?;
    Ok(PlaylistSummary {
        id: PlaylistId::new(doc.id).map_err(|_| corrupt_err("invalid playlist id"))?,
        name: doc.name,
        comment: doc.comment,
        owner: doc.owner,
        public: doc.public,
        song_count: doc.song_count,
        duration_ms: doc.duration_ms,
        created_at_ms: doc.created_at_ms,
        updated_at_ms: doc.updated_at_ms,
    })
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct PlayQueueDoc {
    track_ids: Vec<String>,
    current_index: Option<usize>,
    position_ms: u64,
    changed_by: String,
    changed_at_ms: u64,
}

pub(crate) fn encode_play_queue(queue: &PlayQueue) -> Fallible<String> {
    to_json(&PlayQueueDoc {
        track_ids: queue
            .track_ids
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect(),
        current_index: queue.current_index,
        position_ms: queue.position_ms,
        changed_by: queue.changed_by.clone(),
        changed_at_ms: queue.changed_at_ms,
    })
}

pub(crate) fn decode_play_queue(raw: &str) -> Fallible<PlayQueue> {
    let doc: PlayQueueDoc = from_json(raw)?;
    let mut track_ids = Vec::with_capacity(doc.track_ids.len());
    for raw_id in doc.track_ids {
        track_ids.push(TrackId::new(raw_id).map_err(|_| corrupt_err("invalid queue track id"))?);
    }
    Ok(PlayQueue {
        track_ids,
        current_index: doc.current_index,
        position_ms: doc.position_ms,
        changed_by: doc.changed_by,
        changed_at_ms: doc.changed_at_ms,
    })
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct WordCueDoc {
    start_ms: u64,
    text: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LyricsLineDoc {
    start_ms: Option<u64>,
    text: String,
    words: Vec<WordCueDoc>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LyricsTrackDoc {
    language: Option<String>,
    description: Option<String>,
    synced: bool,
    lines: Vec<LyricsLineDoc>,
}

pub(crate) fn encode_lyrics(tracks: &[LyricsTrack]) -> Fallible<String> {
    let docs: Vec<LyricsTrackDoc> = tracks
        .iter()
        .map(|track| LyricsTrackDoc {
            language: track.language.clone(),
            description: track.description.clone(),
            synced: track.synced,
            lines: track
                .lines
                .iter()
                .map(|line| LyricsLineDoc {
                    start_ms: line.start_ms,
                    text: line.text.clone(),
                    words: line
                        .words
                        .iter()
                        .map(|word| WordCueDoc {
                            start_ms: word.start_ms,
                            text: word.text.clone(),
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    to_json(&docs)
}

pub(crate) fn decode_lyrics(raw: &str) -> Fallible<Vec<LyricsTrack>> {
    let docs: Vec<LyricsTrackDoc> = from_json(raw)?;
    Ok(docs
        .into_iter()
        .map(|track| LyricsTrack {
            language: track.language,
            description: track.description,
            synced: track.synced,
            lines: track
                .lines
                .into_iter()
                .map(|line| LyricsLine {
                    start_ms: line.start_ms,
                    text: line.text,
                    words: line
                        .words
                        .into_iter()
                        .map(|word| WordCue {
                            start_ms: word.start_ms,
                            text: word.text,
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect())
}
