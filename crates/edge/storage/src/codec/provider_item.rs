//! JSON payload codecs for cached [`ProviderItem`] and [`MixSection`] rows.

use super::federation::{EntityMetaDoc, ProviderArtistDoc};
use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    Delivery, EntityKind, Fallible, Mix, MixKind, MixSection, MixSectionState, ProviderArtist,
    ProviderItem,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ProviderItemDoc {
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
    delivery: String,
    playable_formats: Vec<String>,
    provider_liked: Option<bool>,
    region: Option<String>,
    meta: EntityMetaDoc,
}

impl ProviderItemDoc {
    fn from_domain(item: &ProviderItem) -> Self {
        Self {
            id: item.id.clone(),
            kind: item.kind.as_str().to_owned(),
            title: item.title.clone(),
            artists: item
                .artists
                .iter()
                .map(|a| ProviderArtistDoc {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    role: a.role.clone(),
                })
                .collect(),
            album_ref: item.album_ref.clone(),
            album_name: item.album_name.clone(),
            duration_ms: item.duration_ms,
            isrc: item.isrc.clone(),
            art_id: item.art_id.clone(),
            explicit: item.explicit,
            track_number: item.track_number,
            disc_number: item.disc_number,
            year: item.year,
            delivery: item.delivery.as_str().to_owned(),
            playable_formats: item.playable_formats.clone(),
            provider_liked: item.provider_liked,
            region: item.region.clone(),
            meta: EntityMetaDoc::from_domain(&item.meta),
        }
    }

    fn into_domain(self) -> Fallible<ProviderItem> {
        let kind = EntityKind::parse(&self.kind)
            .ok_or_else(|| corrupt_err(format!("invalid provider item kind: {}", self.kind)))?;
        let delivery = Delivery::parse(&self.delivery).ok_or_else(|| {
            corrupt_err(format!("invalid provider item delivery: {}", self.delivery))
        })?;
        Ok(ProviderItem {
            id: self.id,
            kind,
            title: self.title,
            artists: self
                .artists
                .into_iter()
                .map(|a| ProviderArtist {
                    id: a.id,
                    name: a.name,
                    role: a.role,
                })
                .collect(),
            album_ref: self.album_ref,
            album_name: self.album_name,
            duration_ms: self.duration_ms,
            isrc: self.isrc,
            art_id: self.art_id,
            explicit: self.explicit,
            track_number: self.track_number,
            disc_number: self.disc_number,
            year: self.year,
            delivery,
            playable_formats: self.playable_formats,
            provider_liked: self.provider_liked,
            region: self.region,
            meta: self.meta.into_domain(),
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct MixDoc {
    kind: String,
    item: ProviderItemDoc,
}

pub(crate) fn encode_provider_item(item: &ProviderItem) -> Fallible<String> {
    to_json(&ProviderItemDoc::from_domain(item))
}

pub(crate) fn decode_provider_item(raw: &str) -> Fallible<ProviderItem> {
    from_json::<ProviderItemDoc>(raw)?.into_domain()
}

pub(crate) fn encode_mixes(mixes: &[Mix]) -> Fallible<String> {
    let docs: Vec<MixDoc> = mixes
        .iter()
        .map(|m| MixDoc {
            kind: m.kind.as_str().to_owned(),
            item: ProviderItemDoc::from_domain(&m.item),
        })
        .collect();
    to_json(&docs)
}

pub(crate) fn decode_mix_section(
    provider: String,
    provider_name: String,
    raw: &str,
) -> Fallible<MixSection> {
    let docs: Vec<MixDoc> = from_json(raw)?;
    let mut mixes = Vec::with_capacity(docs.len());
    for doc in docs {
        let Some(kind) = MixKind::parse(&doc.kind) else {
            continue;
        };
        mixes.push(Mix {
            kind,
            item: doc.item.into_domain()?,
        });
    }
    Ok(MixSection {
        provider,
        provider_name,
        state: MixSectionState::Ok,
        error: None,
        mixes,
    })
}
