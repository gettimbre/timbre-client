//! JSON payload codec for stored [`FederatedEntity`] snapshots.

use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    Delivery, EntityKind, EntitySourceLink, Fallible, FederatedEntity, ProviderArtist,
    Unavailability,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ProviderArtistDoc {
    id: String,
    name: String,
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
    })
}
