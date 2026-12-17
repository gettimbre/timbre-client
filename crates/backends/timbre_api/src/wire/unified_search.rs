//! Wire DTOs and conversions for `GET /api/v1/search/unified`.

use crate::events::invalid_response;
use crate::wire::federation::ProviderArtistWire;
use crate::wire::federation_meta::EntityMetaWire;
use serde::Deserialize;
use timbre_client_kernel::{
    Delivery, EntityKind, Fallible, ProviderArtist, QualityTier, SourceQuality, UnifiedSearchItem,
    UnifiedSearchResponse, UnifiedSource, UnifiedSourceState, UnifiedSourceStatus,
};

#[derive(Deserialize)]
pub(crate) struct SourceQualityWire {
    pub(crate) tier: String,
    #[serde(default)]
    pub(crate) score: u32,
    #[serde(default)]
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) codec: Option<String>,
    #[serde(default)]
    pub(crate) bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub(crate) sample_rate_hz: Option<u32>,
    #[serde(default)]
    pub(crate) bit_depth: Option<u8>,
    #[serde(default)]
    pub(crate) lossless: bool,
}

#[derive(Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent JSON flags of the server wire schema"
)]
pub(crate) struct UnifiedSourceWire {
    pub(crate) id: String,
    pub(crate) source: String,
    pub(crate) source_name: String,
    pub(crate) delivery: String,
    pub(crate) quality: SourceQualityWire,
    #[serde(default)]
    pub(crate) playable: bool,
    #[serde(default)]
    pub(crate) is_preview: bool,
    #[serde(default)]
    pub(crate) in_library: bool,
    #[serde(default)]
    pub(crate) is_favorite: bool,
    #[serde(default)]
    pub(crate) art_id: Option<String>,
    #[serde(default)]
    pub(crate) duration_ms: Option<u64>,
    #[serde(default)]
    pub(crate) match_method: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct UnifiedSearchItemWire {
    pub(crate) id: String,
    pub(crate) source: String,
    pub(crate) source_name: String,
    pub(crate) kind: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) artists: Vec<ProviderArtistWire>,
    #[serde(default)]
    pub(crate) album_ref: Option<String>,
    #[serde(default)]
    pub(crate) album_name: Option<String>,
    #[serde(default)]
    pub(crate) duration_ms: Option<u64>,
    #[serde(default)]
    pub(crate) isrc: Option<String>,
    #[serde(default)]
    pub(crate) art_id: Option<String>,
    #[serde(default)]
    pub(crate) explicit: Option<bool>,
    #[serde(default)]
    pub(crate) track_number: Option<u32>,
    #[serde(default)]
    pub(crate) disc_number: Option<u32>,
    #[serde(default)]
    pub(crate) year: Option<u32>,
    pub(crate) delivery: String,
    #[serde(default)]
    pub(crate) playable: bool,
    pub(crate) quality: SourceQualityWire,
    #[serde(default)]
    pub(crate) in_library: bool,
    #[serde(default)]
    pub(crate) is_favorite: bool,
    #[serde(default)]
    pub(crate) library_track_id: Option<String>,
    #[serde(default)]
    pub(crate) playable_formats: Vec<String>,
    #[serde(default)]
    pub(crate) provider_liked: Option<bool>,
    #[serde(default)]
    pub(crate) region: Option<String>,
    #[serde(flatten)]
    pub(crate) meta: EntityMetaWire,
    #[serde(default)]
    pub(crate) sources: Vec<UnifiedSourceWire>,
}

#[derive(Deserialize)]
pub(crate) struct UnifiedSourceStatusWire {
    pub(crate) source: String,
    pub(crate) source_name: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) item_count: usize,
    #[serde(default)]
    pub(crate) elapsed_ms: u64,
    #[serde(default)]
    pub(crate) error: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct UnifiedSearchWire {
    pub(crate) query: String,
    pub(crate) scope: String,
    #[serde(default)]
    pub(crate) items: Vec<UnifiedSearchItemWire>,
    #[serde(default)]
    pub(crate) sources: Vec<UnifiedSourceStatusWire>,
    #[serde(default)]
    pub(crate) degraded: Option<String>,
    #[serde(default)]
    pub(crate) elapsed_ms: u64,
}

pub(crate) fn convert_unified_search(wire: UnifiedSearchWire) -> Fallible<UnifiedSearchResponse> {
    let mut items = Vec::with_capacity(wire.items.len());
    for raw in wire.items {
        items.push(convert_item(raw)?);
    }
    let sources = wire
        .sources
        .into_iter()
        .map(|s| UnifiedSourceStatus {
            source: s.source,
            source_name: s.source_name,
            state: UnifiedSourceState::parse(&s.state).unwrap_or(UnifiedSourceState::Failed),
            item_count: s.item_count,
            elapsed_ms: s.elapsed_ms,
            error: s.error,
        })
        .collect();
    Ok(UnifiedSearchResponse {
        query: wire.query,
        scope: wire.scope,
        items,
        sources,
        degraded: wire.degraded,
        elapsed_ms: wire.elapsed_ms,
    })
}

fn convert_quality(wire: SourceQualityWire) -> SourceQuality {
    SourceQuality {
        tier: QualityTier::parse(&wire.tier).unwrap_or(QualityTier::LossyStandard),
        score: wire.score,
        label: wire.label,
        codec: wire.codec,
        bitrate_kbps: wire.bitrate_kbps,
        sample_rate_hz: wire.sample_rate_hz,
        bit_depth: wire.bit_depth,
        lossless: wire.lossless,
    }
}

fn convert_source(wire: UnifiedSourceWire) -> Fallible<UnifiedSource> {
    let delivery = Delivery::parse(&wire.delivery)
        .ok_or_else(|| invalid_response(format!("unknown delivery {}", wire.delivery)))?;
    Ok(UnifiedSource {
        id: wire.id,
        source: wire.source,
        source_name: wire.source_name,
        delivery,
        quality: convert_quality(wire.quality),
        playable: wire.playable,
        is_preview: wire.is_preview,
        in_library: wire.in_library,
        is_favorite: wire.is_favorite,
        art_id: wire.art_id,
        duration_ms: wire.duration_ms,
        match_method: wire.match_method,
    })
}

fn convert_item(wire: UnifiedSearchItemWire) -> Fallible<UnifiedSearchItem> {
    let kind = EntityKind::parse(&wire.kind)
        .ok_or_else(|| invalid_response(format!("unknown unified item kind {}", wire.kind)))?;
    let delivery = Delivery::parse(&wire.delivery)
        .ok_or_else(|| invalid_response(format!("unknown delivery {}", wire.delivery)))?;
    let mut sources = Vec::with_capacity(wire.sources.len());
    for src in wire.sources {
        sources.push(convert_source(src)?);
    }
    Ok(UnifiedSearchItem {
        id: wire.id,
        source: wire.source,
        source_name: wire.source_name,
        kind,
        title: wire.title,
        artists: wire
            .artists
            .into_iter()
            .map(|a| ProviderArtist {
                id: a.id,
                name: a.name,
                role: a.role,
            })
            .collect(),
        album_ref: wire.album_ref,
        album_name: wire.album_name,
        duration_ms: wire.duration_ms,
        isrc: wire.isrc,
        art_id: wire.art_id,
        explicit: wire.explicit,
        track_number: wire.track_number,
        disc_number: wire.disc_number,
        year: wire.year,
        delivery,
        playable: wire.playable,
        quality: convert_quality(wire.quality),
        in_library: wire.in_library,
        is_favorite: wire.is_favorite,
        library_track_id: wire.library_track_id,
        playable_formats: wire.playable_formats,
        provider_liked: wire.provider_liked,
        region: wire.region,
        meta: wire.meta.into_domain(),
        sources,
    })
}
