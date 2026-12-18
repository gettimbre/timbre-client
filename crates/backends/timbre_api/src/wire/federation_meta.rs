//! Optional provider metadata v2 fields and the extended provider route shapes.

use super::federation::{ProviderArtistWire, ProviderItemWire, convert_provider_item};
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    AudioFormat, AutoRadioBatch, AutoRadioRequest, AutoRadioTrack, EntityMetadata, Fallible,
    Loudness, PreviewInfo, ProviderAlbumPage, ProviderArtist, ProviderArtistPage, ProviderItem,
    StationBatch, StationRequest,
};

#[derive(Deserialize)]
pub(crate) struct LoudnessWire {
    #[serde(default)]
    replay_gain_db: Option<f64>,
    #[serde(default)]
    peak: Option<f64>,
    #[serde(default)]
    lufs: Option<f64>,
}

#[derive(Deserialize)]
pub(crate) struct PreviewWire {
    is_preview: bool,
    #[serde(default)]
    full_duration_ms: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct FormatWire {
    codec: String,
    #[serde(default)]
    bitrate_kbps: Option<u32>,
    #[serde(default)]
    sample_rate_hz: Option<u32>,
    #[serde(default)]
    bit_depth: Option<u8>,
    #[serde(default)]
    lossless: Option<bool>,
}

/// Flattened into both `ProviderItemWire` and `EntityWire`.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct EntityMetaWire {
    release_date: Option<String>,
    genres: Vec<String>,
    tags: Vec<String>,
    bpm: Option<u32>,
    musical_key: Option<String>,
    mbid: Option<String>,
    label: Option<String>,
    upc: Option<String>,
    album_type: Option<String>,
    track_count: Option<u32>,
    permalink_url: Option<String>,
    description: Option<String>,
    play_count: Option<u64>,
    like_count: Option<u64>,
    loudness: Option<LoudnessWire>,
    preview: Option<PreviewWire>,
    formats: Vec<FormatWire>,
    has_lyrics: Option<bool>,
    has_synced_lyrics: Option<bool>,
    ext: Option<serde_json::Value>,
}

impl EntityMetaWire {
    pub(crate) fn into_domain(self) -> EntityMetadata {
        EntityMetadata {
            release_date: self.release_date,
            genres: self.genres,
            tags: self.tags,
            bpm: self.bpm,
            musical_key: self.musical_key,
            mbid: self.mbid,
            label: self.label,
            upc: self.upc,
            album_type: self.album_type,
            track_count: self.track_count,
            permalink_url: self.permalink_url,
            description: self.description,
            play_count: self.play_count,
            like_count: self.like_count,
            loudness: self.loudness.map(|l| Loudness {
                replay_gain_db: l.replay_gain_db,
                peak: l.peak,
                lufs: l.lufs,
            }),
            preview: self.preview.map(|p| PreviewInfo {
                is_preview: p.is_preview,
                full_duration_ms: p.full_duration_ms,
            }),
            formats: self
                .formats
                .into_iter()
                .map(|f| AudioFormat {
                    codec: f.codec,
                    bitrate_kbps: f.bitrate_kbps,
                    sample_rate_hz: f.sample_rate_hz,
                    bit_depth: f.bit_depth,
                    lossless: f.lossless,
                })
                .collect(),
            has_lyrics: self.has_lyrics,
            has_synced_lyrics: self.has_synced_lyrics,
            ext_json: self.ext.filter(|v| !v.is_null()).map(|v| v.to_string()),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct ProviderAlbumWire {
    album: ProviderItemWire,
    #[serde(default)]
    tracks: Vec<ProviderItemWire>,
}

#[derive(Deserialize)]
pub(crate) struct ProviderArtistPageWire {
    artist: ProviderItemWire,
    #[serde(default)]
    top_tracks: Vec<ProviderItemWire>,
    #[serde(default)]
    albums: Vec<ProviderItemWire>,
    #[serde(default)]
    similar: Vec<ProviderItemWire>,
}

#[derive(Deserialize)]
pub(crate) struct StationBatchWire {
    session: String,
    #[serde(default)]
    items: Vec<ProviderItemWire>,
}

#[derive(Serialize)]
pub(crate) struct StationRequestWire<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed_kind: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_ms: Option<u64>,
}

impl<'a> StationRequestWire<'a> {
    pub(crate) fn new(req: &'a StationRequest) -> Self {
        Self {
            action: req.action.as_str(),
            seed: req.seed.as_deref(),
            seed_kind: req.seed_kind.map(timbre_client_kernel::EntityKind::as_str),
            station: req.station.as_deref(),
            session: req.session.as_deref(),
            event: req.event.map(timbre_client_kernel::StationEvent::as_str),
            track: req.track.as_deref(),
            position_ms: req.position_ms,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct TrackIdsWire<'a> {
    pub(crate) track_ids: &'a [String],
}

fn convert_items(items: Vec<ProviderItemWire>) -> Fallible<Vec<ProviderItem>> {
    items.into_iter().map(convert_provider_item).collect()
}

pub(crate) fn convert_provider_album(wire: ProviderAlbumWire) -> Fallible<ProviderAlbumPage> {
    Ok(ProviderAlbumPage {
        album: convert_provider_item(wire.album)?,
        tracks: convert_items(wire.tracks)?,
    })
}

pub(crate) fn convert_provider_artist(
    wire: ProviderArtistPageWire,
) -> Fallible<ProviderArtistPage> {
    Ok(ProviderArtistPage {
        artist: convert_provider_item(wire.artist)?,
        top_tracks: convert_items(wire.top_tracks)?,
        albums: convert_items(wire.albums)?,
        similar: convert_items(wire.similar)?,
    })
}

pub(crate) fn convert_station(wire: StationBatchWire) -> Fallible<StationBatch> {
    Ok(StationBatch {
        session: wire.session,
        items: convert_items(wire.items)?,
    })
}

#[derive(Serialize)]
pub(crate) struct AutoRadioRequestWire<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed_track_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    queue_track_ids: &'a [String],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    recent_track_ids: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

impl<'a> AutoRadioRequestWire<'a> {
    pub(crate) fn new(req: &'a AutoRadioRequest) -> Self {
        Self {
            action: req.action.as_str(),
            seed_track_id: req.seed_track_id.as_deref(),
            session_id: req.session_id.as_deref(),
            queue_track_ids: &req.queue_track_ids,
            recent_track_ids: &req.recent_track_ids,
            limit: req.limit,
            event: req.event.map(timbre_client_kernel::StationEvent::as_str),
            track_id: req.track_id.as_deref(),
            position_ms: req.position_ms,
            duration_ms: req.duration_ms,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct AutoRadioTrackWire {
    id: String,
    title: String,
    #[serde(default)]
    artists: Vec<ProviderArtistWire>,
    #[serde(default)]
    album_ref: Option<String>,
    #[serde(default)]
    album_name: Option<String>,
    #[serde(default)]
    duration_ms: Option<u64>,
    #[serde(default)]
    isrc: Option<String>,
    #[serde(default)]
    art_id: Option<String>,
    #[serde(default)]
    explicit: Option<bool>,
    #[serde(default)]
    year: Option<u32>,
    #[serde(default)]
    discovery_source: String,
    #[serde(default)]
    resolved_source: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct AutoRadioBatchWire {
    session_id: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    items: Vec<AutoRadioTrackWire>,
}

pub(crate) fn convert_auto_radio(wire: AutoRadioBatchWire) -> AutoRadioBatch {
    AutoRadioBatch {
        session_id: wire.session_id,
        source: wire.source,
        items: wire
            .items
            .into_iter()
            .map(|item| AutoRadioTrack {
                id: item.id,
                title: item.title,
                artists: item
                    .artists
                    .into_iter()
                    .map(|a| ProviderArtist {
                        id: a.id,
                        name: a.name,
                        role: a.role,
                    })
                    .collect(),
                album_ref: item.album_ref,
                album_name: item.album_name,
                duration_ms: item.duration_ms,
                isrc: item.isrc,
                art_id: item.art_id,
                explicit: item.explicit,
                year: item.year,
                discovery_source: item.discovery_source,
                resolved_source: item.resolved_source,
            })
            .collect(),
    }
}
