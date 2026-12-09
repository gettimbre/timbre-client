//! JSON codec for hydrated `Track` records.

use super::catalog::{
    CreditDoc, decode_credits, decode_explicit, encode_credits, encode_explicit, parse_opt_art,
};
use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{AlbumId, Fallible, Movement, ReplayGain, Track, TrackId};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct MovementDoc {
    name: Option<String>,
    number: Option<u32>,
    total: Option<u32>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ReplayGainDoc {
    track_gain: Option<f64>,
    track_peak: Option<f64>,
    album_gain: Option<f64>,
    album_peak: Option<f64>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct TrackDoc {
    id: String,
    title: String,
    sort_name: Option<String>,
    album_id: String,
    album: String,
    display_artist: String,
    display_album_artist: String,
    display_composer: String,
    credits: Vec<CreditDoc>,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    year: Option<u32>,
    genres: Vec<String>,
    musicbrainz_id: Option<String>,
    isrc: Vec<String>,
    moods: Vec<String>,
    bpm: Option<u32>,
    comment: Option<String>,
    media_type: Option<String>,
    explicit_status: Option<String>,
    movements: Vec<MovementDoc>,
    groupings: Vec<String>,
    works: Vec<String>,
    show_movement: Option<bool>,
    replay_gain: ReplayGainDoc,
    cover_art_id: Option<String>,
    duration_ms: u64,
    size: u64,
    bitrate_kbps: Option<u32>,
    sample_rate: Option<u32>,
    channels: Option<u8>,
    bit_depth: Option<u8>,
    suffix: String,
    container: Option<String>,
    codec: Option<String>,
    validator: Option<String>,
    created_at_ms: u64,
}

pub(crate) fn encode_track(track: &Track) -> Fallible<String> {
    to_json(&TrackDoc {
        id: track.id.as_str().to_owned(),
        title: track.title.clone(),
        sort_name: track.sort_name.clone(),
        album_id: track.album_id.as_str().to_owned(),
        album: track.album.clone(),
        display_artist: track.display_artist.clone(),
        display_album_artist: track.display_album_artist.clone(),
        display_composer: track.display_composer.clone(),
        credits: encode_credits(&track.credits),
        track_number: track.track_number,
        disc_number: track.disc_number,
        year: track.year,
        genres: track.genres.clone(),
        musicbrainz_id: track.musicbrainz_id.clone(),
        isrc: track.isrc.clone(),
        moods: track.moods.clone(),
        bpm: track.bpm,
        comment: track.comment.clone(),
        media_type: track.media_type.clone(),
        explicit_status: track.explicit_status.map(encode_explicit),
        movements: track
            .movements
            .iter()
            .map(|m| MovementDoc {
                name: m.name.clone(),
                number: m.number,
                total: m.total,
            })
            .collect(),
        groupings: track.groupings.clone(),
        works: track.works.clone(),
        show_movement: track.show_movement,
        replay_gain: ReplayGainDoc {
            track_gain: track.replay_gain.track_gain,
            track_peak: track.replay_gain.track_peak,
            album_gain: track.replay_gain.album_gain,
            album_peak: track.replay_gain.album_peak,
        },
        cover_art_id: track.cover_art_id.as_ref().map(|a| a.as_str().to_owned()),
        duration_ms: track.duration_ms,
        size: track.size,
        bitrate_kbps: track.bitrate_kbps,
        sample_rate: track.sample_rate,
        channels: track.channels,
        bit_depth: track.bit_depth,
        suffix: track.suffix.clone(),
        container: track.container.clone(),
        codec: track.codec.clone(),
        validator: track.validator.clone(),
        created_at_ms: track.created_at_ms,
    })
}

pub(crate) fn decode_track(raw: &str) -> Fallible<Track> {
    let doc: TrackDoc = from_json(raw)?;
    Ok(Track {
        id: TrackId::new(doc.id).map_err(|_| corrupt_err("invalid track id"))?,
        title: doc.title,
        sort_name: doc.sort_name,
        album_id: AlbumId::new(doc.album_id).map_err(|_| corrupt_err("invalid track album id"))?,
        album: doc.album,
        display_artist: doc.display_artist,
        display_album_artist: doc.display_album_artist,
        display_composer: doc.display_composer,
        credits: decode_credits(doc.credits)?,
        track_number: doc.track_number,
        disc_number: doc.disc_number,
        year: doc.year,
        genres: doc.genres,
        musicbrainz_id: doc.musicbrainz_id,
        isrc: doc.isrc,
        moods: doc.moods,
        bpm: doc.bpm,
        comment: doc.comment,
        media_type: doc.media_type,
        explicit_status: doc.explicit_status.as_deref().and_then(decode_explicit),
        movements: doc
            .movements
            .into_iter()
            .map(|m| Movement {
                name: m.name,
                number: m.number,
                total: m.total,
            })
            .collect(),
        groupings: doc.groupings,
        works: doc.works,
        show_movement: doc.show_movement,
        replay_gain: ReplayGain {
            track_gain: doc.replay_gain.track_gain,
            track_peak: doc.replay_gain.track_peak,
            album_gain: doc.replay_gain.album_gain,
            album_peak: doc.replay_gain.album_peak,
        },
        cover_art_id: parse_opt_art(doc.cover_art_id)?,
        duration_ms: doc.duration_ms,
        size: doc.size,
        bitrate_kbps: doc.bitrate_kbps,
        sample_rate: doc.sample_rate,
        channels: doc.channels,
        bit_depth: doc.bit_depth,
        suffix: doc.suffix,
        container: doc.container,
        codec: doc.codec,
        validator: doc.validator,
        created_at_ms: doc.created_at_ms,
    })
}
