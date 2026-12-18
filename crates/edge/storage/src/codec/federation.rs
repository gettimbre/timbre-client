//! JSON payload codec for stored [`FederatedEntity`] snapshots.

use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    AudioFormat, Delivery, EntityKind, EntityMetadata, EntitySourceLink, Fallible, FederatedEntity,
    Loudness, PreviewInfo, ProviderArtist, Unavailability,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ProviderArtistDoc {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) role: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct AudioFormatDoc {
    codec: String,
    bitrate_kbps: Option<u32>,
    sample_rate_hz: Option<u32>,
    bit_depth: Option<u8>,
    lossless: Option<bool>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LoudnessDoc {
    replay_gain_db: Option<f64>,
    peak: Option<f64>,
    lufs: Option<f64>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct PreviewDoc {
    is_preview: bool,
    full_duration_ms: Option<u64>,
}

// Payloads written before metadata v2 have no `meta` key and decode to defaults.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct EntityMetaDoc {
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
    loudness: Option<LoudnessDoc>,
    preview: Option<PreviewDoc>,
    formats: Vec<AudioFormatDoc>,
    has_lyrics: Option<bool>,
    has_synced_lyrics: Option<bool>,
    ext_json: Option<String>,
}

impl EntityMetaDoc {
    pub(crate) fn from_domain(m: &EntityMetadata) -> Self {
        Self {
            release_date: m.release_date.clone(),
            genres: m.genres.clone(),
            tags: m.tags.clone(),
            bpm: m.bpm,
            musical_key: m.musical_key.clone(),
            mbid: m.mbid.clone(),
            label: m.label.clone(),
            upc: m.upc.clone(),
            album_type: m.album_type.clone(),
            track_count: m.track_count,
            permalink_url: m.permalink_url.clone(),
            description: m.description.clone(),
            play_count: m.play_count,
            like_count: m.like_count,
            loudness: m.loudness.map(|l| LoudnessDoc {
                replay_gain_db: l.replay_gain_db,
                peak: l.peak,
                lufs: l.lufs,
            }),
            preview: m.preview.map(|p| PreviewDoc {
                is_preview: p.is_preview,
                full_duration_ms: p.full_duration_ms,
            }),
            formats: m
                .formats
                .iter()
                .map(|f| AudioFormatDoc {
                    codec: f.codec.clone(),
                    bitrate_kbps: f.bitrate_kbps,
                    sample_rate_hz: f.sample_rate_hz,
                    bit_depth: f.bit_depth,
                    lossless: f.lossless,
                })
                .collect(),
            has_lyrics: m.has_lyrics,
            has_synced_lyrics: m.has_synced_lyrics,
            ext_json: m.ext_json.clone(),
        }
    }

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
            ext_json: self.ext_json,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct EntitySourceLinkDoc {
    source: String,
    native: String,
    delivery: String,
    origin: String,
    confidence: u8,
    quality_hint: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FederatedEntityDoc {
    id: String,
    kind: String,
    title: String,
    artists: Vec<ProviderArtistDoc>,
    album_ref: Option<String>,
    album_name: Option<String>,
    duration_ms: Option<u64>,
    isrc: Option<String>,
    art_id: Option<String>,
    explicit: Option<bool>,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    year: Option<u32>,
    region: Option<String>,
    playable_formats: Vec<String>,
    provider_liked: Option<bool>,
    rev: u64,
    seq: u64,
    sources: Vec<EntitySourceLinkDoc>,
    unavailable: Option<String>,
    meta: EntityMetaDoc,
}

pub(crate) fn encode_federated_entity(entity: &FederatedEntity) -> Fallible<String> {
    to_json(&FederatedEntityDoc {
        id: entity.id.clone(),
        kind: entity.kind.as_str().to_owned(),
        title: entity.title.clone(),
        artists: entity
            .artists
            .iter()
            .map(|a| ProviderArtistDoc {
                id: a.id.clone(),
                name: a.name.clone(),
                role: a.role.clone(),
            })
            .collect(),
        album_ref: entity.album_ref.clone(),
        album_name: entity.album_name.clone(),
        duration_ms: entity.duration_ms,
        isrc: entity.isrc.clone(),
        art_id: entity.art_id.clone(),
        explicit: entity.explicit,
        track_number: entity.track_number,
        disc_number: entity.disc_number,
        year: entity.year,
        region: entity.region.clone(),
        playable_formats: entity.playable_formats.clone(),
        provider_liked: entity.provider_liked,
        rev: entity.rev,
        seq: entity.seq,
        sources: entity
            .sources
            .iter()
            .map(|s| EntitySourceLinkDoc {
                source: s.source.clone(),
                native: s.native.clone(),
                delivery: s.delivery.as_str().to_owned(),
                origin: s.origin.clone(),
                confidence: s.confidence,
                quality_hint: s.quality_hint.clone(),
            })
            .collect(),
        unavailable: entity.unavailable.map(|u| u.as_str().to_owned()),
        meta: EntityMetaDoc::from_domain(&entity.meta),
    })
}

pub(crate) fn decode_federated_entity(raw: &str) -> Fallible<FederatedEntity> {
    let doc: FederatedEntityDoc = from_json(raw)?;
    let kind = EntityKind::parse(&doc.kind)
        .ok_or_else(|| corrupt_err(format!("invalid federated entity kind: {}", doc.kind)))?;
    let mut sources = Vec::with_capacity(doc.sources.len());
    for link in doc.sources {
        let delivery = Delivery::parse(&link.delivery).ok_or_else(|| {
            corrupt_err(format!(
                "invalid federated source delivery: {}",
                link.delivery
            ))
        })?;
        sources.push(EntitySourceLink {
            source: link.source,
            native: link.native,
            delivery,
            origin: link.origin,
            confidence: link.confidence,
            quality_hint: link.quality_hint,
        });
    }
    let unavailable = doc.unavailable.as_deref().and_then(Unavailability::parse);
    Ok(FederatedEntity {
        id: doc.id,
        kind,
        title: doc.title,
        artists: doc
            .artists
            .into_iter()
            .map(|a| ProviderArtist {
                id: a.id,
                name: a.name,
                role: a.role,
            })
            .collect(),
        album_ref: doc.album_ref,
        album_name: doc.album_name,
        duration_ms: doc.duration_ms,
        isrc: doc.isrc,
        art_id: doc.art_id,
        explicit: doc.explicit,
        track_number: doc.track_number,
        disc_number: doc.disc_number,
        year: doc.year,
        region: doc.region,
        playable_formats: doc.playable_formats,
        provider_liked: doc.provider_liked,
        rev: doc.rev,
        seq: doc.seq,
        sources,
        unavailable,
        meta: doc.meta.into_domain(),
    })
}
