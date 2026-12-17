//! Unified deduplicated search models (`GET /api/v1/search/unified`).

use super::{
    Delivery, EntityKind, EntityMetadata, EntitySourceLink, FederatedEntity, ProviderArtist,
    ProviderItem,
};
use crate::ids::TrackId;
use crate::model::Track;

/// Coarse audio quality tier ordered from unplayable catalog-only to local lossless.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QualityTier {
    /// Catalog-only, DRM-blocked, or preview-only item.
    #[default]
    CatalogOnly = 0,
    /// Low-bitrate lossy stream (<= 128 kbps).
    LossyLow = 1,
    /// Standard lossy stream (Opus 160 / 144-255 kbps).
    LossyStandard = 2,
    /// High-bitrate MP3 stream (320 kbps).
    LossyMp3High = 3,
    /// High-bitrate modern lossy stream (AAC / Opus / Vorbis >= 256 kbps).
    LossyHigh = 4,
    /// Playable remote lossless / Hi-Res stream.
    RemoteLossless = 5,
    /// Local library lossless file.
    LocalLossless = 6,
}

impl QualityTier {
    /// Parse a wire quality tier label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "catalog_only" => Some(Self::CatalogOnly),
            "lossy_low" => Some(Self::LossyLow),
            "lossy_standard" => Some(Self::LossyStandard),
            "lossy_mp3_high" => Some(Self::LossyMp3High),
            "lossy_high" => Some(Self::LossyHigh),
            "remote_lossless" => Some(Self::RemoteLossless),
            "local_lossless" => Some(Self::LocalLossless),
            _ => None,
        }
    }

    /// Whether this tier represents lossless audio.
    pub const fn is_lossless(self) -> bool {
        matches!(self, Self::RemoteLossless | Self::LocalLossless)
    }

    /// Numeric tier rank (`0..=6`) without integer casting.
    pub const fn rank(self) -> u8 {
        match self {
            Self::CatalogOnly => 0,
            Self::LossyLow => 1,
            Self::LossyStandard => 2,
            Self::LossyMp3High => 3,
            Self::LossyHigh => 4,
            Self::RemoteLossless => 5,
            Self::LocalLossless => 6,
        }
    }
}

/// Ranked audio quality summary for one source option.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceQuality {
    /// Coarse playback tier.
    pub tier: QualityTier,
    /// Monotonic rank score (higher wins).
    pub score: u32,
    /// Compact display badge (for example `"FLAC"`, `"320k"`, `"OPUS"`).
    pub label: String,
    /// Canonical codec name when known.
    pub codec: Option<String>,
    /// Bitrate in kbps when known.
    pub bitrate_kbps: Option<u32>,
    /// Sample rate in Hz when known.
    pub sample_rate_hz: Option<u32>,
    /// Bits per sample when known.
    pub bit_depth: Option<u8>,
    /// Whether the rendition is lossless.
    pub lossless: bool,
}

/// One source option inside a deduplicated [`UnifiedSearchItem`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent source state flags mirrored from the server wire schema"
)]
pub struct UnifiedSource {
    /// Wire entity identifier (`tr-...` or `<provider>~<native>`).
    pub id: String,
    /// Source identifier (`"library"` or provider id).
    pub source: String,
    /// Human-readable source label.
    pub source_name: String,
    /// Delivery class for this source.
    pub delivery: Delivery,
    /// Quality metadata for this source.
    pub quality: SourceQuality,
    /// Whether this source can stream full audio.
    pub playable: bool,
    /// Whether this source only offers a truncated preview.
    pub is_preview: bool,
    /// Whether this source belongs to the local library.
    pub in_library: bool,
    /// Whether this specific source id is starred by the user.
    pub is_favorite: bool,
    /// Optional artwork id from this source.
    pub art_id: Option<String>,
    /// Reported duration in milliseconds when known.
    pub duration_ms: Option<u64>,
    /// Deduplication match method (`"isrc"` or `"metadata"`) for alternatives.
    pub match_method: Option<String>,
}

/// One deduplicated search result with best-quality primary selection and
/// ordered alternative sources.
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedSearchItem {
    /// Wire identifier of the selected primary source.
    pub id: String,
    /// Source identifier of the selected primary source (`"library"` or provider id).
    pub source: String,
    /// Human-readable source name of the selected primary source.
    pub source_name: String,
    /// Entity kind.
    pub kind: EntityKind,
    /// Display title.
    pub title: String,
    /// Inline credited artists.
    pub artists: Vec<ProviderArtist>,
    /// Parent album wire id when known.
    pub album_ref: Option<String>,
    /// Parent album title when known.
    pub album_name: Option<String>,
    /// Duration in milliseconds when known.
    pub duration_ms: Option<u64>,
    /// ISRC when known.
    pub isrc: Option<String>,
    /// Artwork wire id (`al-...` or `pa~...`) when available.
    pub art_id: Option<String>,
    /// Explicit flag when known.
    pub explicit: Option<bool>,
    /// Track number when known.
    pub track_number: Option<u32>,
    /// Disc number when known.
    pub disc_number: Option<u32>,
    /// Release year when known.
    pub year: Option<u32>,
    /// Audio delivery class of the selected primary source.
    pub delivery: Delivery,
    /// Whether the selected primary source can stream full audio.
    pub playable: bool,
    /// Best quality metadata of the selected primary source.
    pub quality: SourceQuality,
    /// `true` when any source in this deduplicated group belongs to the local library.
    pub in_library: bool,
    /// `true` when any source in this deduplicated group is in the user's favorites.
    pub is_favorite: bool,
    /// Local library track id when `in_library` is true.
    pub library_track_id: Option<String>,
    /// Playable format hints reported by the primary source.
    pub playable_formats: Vec<String>,
    /// Upstream liked flag when reported.
    pub provider_liked: Option<bool>,
    /// Storefront/region when known.
    pub region: Option<String>,
    /// Extended descriptive metadata.
    pub meta: EntityMetadata,
    /// Ordered sources in this deduplicated group (index 0 is primary, rest are alternatives).
    pub sources: Vec<UnifiedSource>,
}

impl UnifiedSearchItem {
    /// Convert the primary (or chosen) source into a [`ProviderItem`] for
    /// existing remote entity persistence, playlist picking, and favorites wiring.
    pub fn to_provider_item(&self) -> ProviderItem {
        ProviderItem {
            id: self.id.clone(),
            kind: self.kind,
            title: self.title.clone(),
            artists: self.artists.clone(),
            album_ref: self.album_ref.clone(),
            album_name: self.album_name.clone(),
            duration_ms: self.duration_ms,
            isrc: self.isrc.clone(),
            art_id: self.art_id.clone(),
            explicit: self.explicit,
            track_number: self.track_number,
            disc_number: self.disc_number,
            year: self.year,
            delivery: self.delivery,
            playable_formats: self.playable_formats.clone(),
            provider_liked: self.provider_liked,
            region: self.region.clone(),
            meta: self.meta.clone(),
        }
    }

    /// Project the primary source into a [`FederatedEntity`] with all linked sources.
    pub fn to_federated_entity(&self) -> FederatedEntity {
        let mut entity = self.to_provider_item().to_federated_entity();
        if !self.sources.is_empty() {
            entity.sources = self
                .sources
                .iter()
                .map(|src| {
                    let (source, native) = src
                        .id
                        .split_once('~')
                        .map_or(("local", src.id.as_str()), |(p, n)| (p, n));
                    EntitySourceLink {
                        source: source.to_owned(),
                        native: native.to_owned(),
                        delivery: src.delivery,
                        origin: src
                            .match_method
                            .clone()
                            .unwrap_or_else(|| "origin".to_owned()),
                        confidence: 100,
                        quality_hint: (!src.quality.label.is_empty())
                            .then(|| src.quality.label.clone()),
                    }
                })
                .collect();
        }
        entity
    }

    /// Project the primary source into a renderable/playable [`Track`].
    pub fn to_track(&self) -> Option<Track> {
        let mut track = self.to_federated_entity().to_track()?;
        apply_quality_to_track(&mut track, &self.quality);
        Some(track)
    }

    /// Project a specific source from [`Self::sources`] into a playable [`Track`].
    pub fn source_to_track(&self, source: &UnifiedSource) -> Option<Track> {
        let mut track = self.to_track()?;
        track.id = TrackId::new(source.id.clone()).ok()?;
        if let Some(dur) = source.duration_ms.filter(|&ms| ms > 0) {
            track.duration_ms = dur;
        }
        if let Some(art) = source
            .art_id
            .as_deref()
            .and_then(|raw| crate::ids::ArtId::new(raw).ok())
        {
            track.cover_art_id = Some(art);
        }
        apply_quality_to_track(&mut track, &source.quality);
        Some(track)
    }

    /// Build the ordered fallback chain of remaining playable sources after `chosen_id`.
    pub fn playable_alternatives(&self, chosen_id: &str) -> Vec<Track> {
        self.sources
            .iter()
            .filter(|s| s.playable && s.id != chosen_id)
            .filter_map(|s| self.source_to_track(s))
            .collect()
    }
}

fn apply_quality_to_track(track: &mut Track, quality: &SourceQuality) {
    if let Some(codec) = &quality.codec {
        track.codec = Some(codec.clone());
    }
    if quality.bitrate_kbps.is_some() {
        track.bitrate_kbps = quality.bitrate_kbps;
    }
    if quality.sample_rate_hz.is_some() {
        track.sample_rate = quality.sample_rate_hz;
    }
    if quality.bit_depth.is_some() {
        track.bit_depth = quality.bit_depth;
    }
}

/// Outcome of querying one source during a unified search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnifiedSourceState {
    /// Source answered within the timeout.
    Ok,
    /// Source exceeded the per-provider deadline.
    TimedOut,
    /// Source returned a failure.
    Failed,
    /// Source was skipped (unlinked, disabled, or unhealthy).
    Skipped,
}

impl UnifiedSourceState {
    /// Parse a wire state string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ok" => Some(Self::Ok),
            "timed_out" => Some(Self::TimedOut),
            "failed" => Some(Self::Failed),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }
}

/// Per-source timing and degradation report from `GET /api/v1/search/unified`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedSourceStatus {
    /// Source identifier (`"library"` or provider id).
    pub source: String,
    /// Human-readable source label.
    pub source_name: String,
    /// Execution outcome.
    pub state: UnifiedSourceState,
    /// Raw items returned before deduplication.
    pub item_count: usize,
    /// Elapsed milliseconds spent querying this source.
    pub elapsed_ms: u64,
    /// Optional short error code or reason when degraded.
    pub error: Option<String>,
}

/// Response from `GET /api/v1/search/unified`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnifiedSearchResponse {
    /// Trimmed query searched.
    pub query: String,
    /// Scope label (`"all"`, `"library"`, or provider id).
    pub scope: String,
    /// Deduplicated, best-quality-selected results.
    pub items: Vec<UnifiedSearchItem>,
    /// Per-source timing and status diagnostics.
    pub sources: Vec<UnifiedSourceStatus>,
    /// Optional non-fatal degradation notice.
    pub degraded: Option<String>,
    /// Total server wall-clock elapsed milliseconds.
    pub elapsed_ms: u64,
}
