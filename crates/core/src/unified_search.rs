//! Pure headless unified-search helpers: instant local/favorites projections,
//! seamless merge with server deduplicated results (zero duplicates, preserving
//! top library/favorites section), and compact source/quality formatting.

use crate::search::{SearchIndex, fold_text};
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, FederatedEntity, ProviderArtist, ProviderStatus,
    QualityTier, SourceQuality, Track, TrackId, UnifiedSearchItem, UnifiedSource,
    effective_entity_delivery,
};

const LOSSLESS_EXTS: &[&str] = &[
    "flac", "alac", "wav", "aiff", "aif", "pcm", "wv", "wavpack", "ape", "dsf", "dff", "dsd",
];
const MERGE_DURATION_TOLERANCE_MS: u64 = 4_000;

/// Build instant Frame-0 unified items from mirrored favorites (both local and
/// remote starred tracks) and the local `SearchIndex`, ranking favorites first.
#[expect(
    clippy::too_many_arguments,
    reason = "pure projection reads catalog slices, favorite sets, entities, providers, and index"
)]
pub fn build_instant_local_hits<S1: BuildHasher, S2: BuildHasher, S3: BuildHasher>(
    query: &str,
    tracks: &[Track],
    track_index: &HashMap<TrackId, u32, S1>,
    favorite_tracks: &[Track],
    favorite_ids: &HashSet<TrackId, S2>,
    entities_by_id: &HashMap<String, FederatedEntity, S3>,
    providers: &[ProviderStatus],
    search_index: &SearchIndex,
    limit: usize,
) -> Vec<UnifiedSearchItem> {
    let trimmed = query.trim();
    if trimmed.is_empty() || limit == 0 {
        return Vec::new();
    }
    let folded_q = fold_text(trimmed);
    let q_tokens: Vec<&str> = folded_q.split_whitespace().collect();
    if folded_q.is_empty() {
        return Vec::new();
    }

    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut out: Vec<UnifiedSearchItem> = Vec::new();

    // 1. Starred tracks (both local and remote federated favorites) rise first.
    for fav in favorite_tracks {
        if out.len() >= limit {
            break;
        }
        if track_matches_query(fav, &folded_q, &q_tokens)
            && seen_ids.insert(fav.id.as_str().to_owned())
        {
            out.push(track_to_unified_item(
                fav,
                !fav.id.is_remote(),
                true,
                entities_by_id,
                providers,
            ));
        }
    }

    // 2. Local library instant search matches follow without duplicating favorites.
    for hit in search_index.search(trimmed, limit) {
        if out.len() >= limit {
            break;
        }
        if !seen_ids.insert(hit.entry.id.as_str().to_owned()) {
            continue;
        }
        let Some(&raw_idx) = track_index.get(&hit.entry.id) else {
            continue;
        };
        let Some(track) = usize::try_from(raw_idx).ok().and_then(|i| tracks.get(i)) else {
            continue;
        };
        let is_fav = favorite_ids.contains(&track.id);
        out.push(track_to_unified_item(
            track,
            true,
            is_fav,
            entities_by_id,
            providers,
        ));
    }

    out
}

/// Merge server-returned deduplicated items with Frame-0 local/favorites hits
/// seamlessly: any local hit already deduplicated by the server is upgraded in
/// place with the server's best-quality source and alternatives (no duplicate
/// below), while unmatched local/favorites hits remain pinned at the top.
pub fn merge_unified_results(
    local_instant: &[UnifiedSearchItem],
    remote_unified: Vec<UnifiedSearchItem>,
) -> Vec<UnifiedSearchItem> {
    if local_instant.is_empty() {
        return remote_unified;
    }
    if remote_unified.is_empty() {
        return local_instant.to_vec();
    }

    let mut claimed_remote: Vec<bool> = vec![false; remote_unified.len()];
    let mut top_section: Vec<UnifiedSearchItem> = Vec::with_capacity(local_instant.len());

    for local in local_instant {
        if let Some((idx, server_item)) = remote_unified.iter().enumerate().find(|(idx, cand)| {
            !claimed_remote.get(*idx).copied().unwrap_or(false) && items_same_recording(local, cand)
        }) {
            if let Some(slot) = claimed_remote.get_mut(idx) {
                *slot = true;
            }
            let mut upgraded = server_item.clone();
            upgraded.in_library |= local.in_library;
            upgraded.is_favorite |= local.is_favorite;
            upgraded.library_track_id = upgraded
                .library_track_id
                .or_else(|| local.library_track_id.clone());
            upgraded.art_id = upgraded.art_id.or_else(|| local.art_id.clone());
            top_section.push(upgraded);
        } else {
            top_section.push(local.clone());
        }
    }

    // Any additional server items flagged `in_library || is_favorite` join the
    // top section; remaining remote-only items follow in server rank order.
    let mut remote_section: Vec<UnifiedSearchItem> = Vec::new();
    for (idx, item) in remote_unified.into_iter().enumerate() {
        if claimed_remote.get(idx).copied().unwrap_or(false) {
            continue;
        }
        if item.in_library || item.is_favorite {
            top_section.push(item);
        } else {
            remote_section.push(item);
        }
    }

    top_section.extend(remote_section);
    top_section
}

/// Concise source display label used in monochrome row badges (e.g. `Yandex`, `TIDAL`, `Library`).
pub fn short_source_name(source_id: &str, display_name: &str) -> String {
    match source_id {
        "library" | "local" => "Library".to_owned(),
        "yandex" => "Yandex".to_owned(),
        "tidal" => "TIDAL".to_owned(),
        "qobuz" => "Qobuz".to_owned(),
        "ytm" | "youtube" | "ytmusic" => "YouTube".to_owned(),
        "soundcloud" | "sc" => "SoundCloud".to_owned(),
        "spotify" => "Spotify".to_owned(),
        "bandcamp" => "Bandcamp".to_owned(),
        _ => {
            let trimmed = display_name.trim();
            if trimmed.is_empty() {
                source_id.to_owned()
            } else {
                trimmed.to_owned()
            }
        }
    }
}

/// Compact source indicator string for a track row (for example `"Yandex +2"` with a middle dot, or `"TIDAL"`).
pub fn compact_source_indicator(item: &UnifiedSearchItem) -> String {
    let primary = short_source_name(&item.source, &item.source_name);
    let extra = item.sources.len().saturating_sub(1);
    if extra > 0 {
        format!("{primary} \u{00b7} +{extra}")
    } else {
        primary
    }
}

fn items_same_recording(local: &UnifiedSearchItem, remote: &UnifiedSearchItem) -> bool {
    if local.kind != remote.kind {
        return false;
    }
    if local.id == remote.id
        || remote.library_track_id.as_deref() == Some(local.id.as_str())
        || remote.sources.iter().any(|s| s.id == local.id)
        || local.sources.iter().any(|s| s.id == remote.id)
    {
        return true;
    }
    if let (Some(a), Some(b)) = (local.isrc.as_deref(), remote.isrc.as_deref()) {
        let norm = |s: &str| -> String {
            s.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_uppercase())
                .collect()
        };
        let na = norm(a);
        if !na.is_empty() && na == norm(b) {
            return true;
        }
    }
    let title_a = fold_text(&local.title);
    let title_b = fold_text(&remote.title);
    if title_a.is_empty() || title_a != title_b {
        return false;
    }
    let artist_of =
        |it: &UnifiedSearchItem| it.artists.first().map_or_default(|a| fold_text(&a.name));
    let artist_a = artist_of(local);
    if artist_a.is_empty() || artist_a != artist_of(remote) {
        return false;
    }
    match (local.duration_ms, remote.duration_ms) {
        (Some(da), Some(db)) if da > 0 && db > 0 => da.abs_diff(db) <= MERGE_DURATION_TOLERANCE_MS,
        _ => true,
    }
}

fn track_matches_query(track: &Track, folded_q: &str, tokens: &[&str]) -> bool {
    let title = fold_text(&track.title);
    let artist = fold_text(&track.display_artist);
    let album = fold_text(&track.album);
    if title.contains(folded_q) || artist.contains(folded_q) || album.contains(folded_q) {
        return true;
    }
    tokens.len() > 1
        && tokens
            .iter()
            .all(|t| title.contains(t) || artist.contains(t) || album.contains(t))
}

fn track_to_unified_item<S: BuildHasher>(
    track: &Track,
    in_library: bool,
    is_favorite: bool,
    entities_by_id: &HashMap<String, FederatedEntity, S>,
    providers: &[ProviderStatus],
) -> UnifiedSearchItem {
    let source = track
        .id
        .provider_id()
        .map_or_else(|| "library".to_owned(), str::to_owned);
    let source_name = if source == "library" {
        "Library".to_owned()
    } else {
        providers
            .iter()
            .find(|p| p.id == source)
            .map_or_else(|| source.clone(), |p| p.display_name.clone())
    };
    let (delivery, playable) =
        if !in_library && let Some(entity) = entities_by_id.get(track.id.as_str()) {
            match effective_entity_delivery(entity, providers, false) {
                Ok(d) => (d, true),
                Err(_) => (Delivery::ClientDrm, false),
            }
        } else {
            (Delivery::Bytes, true)
        };
    let quality = derive_track_quality(track, in_library, playable);
    let duration_ms = (track.duration_ms > 0).then_some(track.duration_ms);
    let art_id = track.cover_art_id.as_ref().map(|a| a.as_str().to_owned());
    let artists = (!track.display_artist.trim().is_empty())
        .then(|| ProviderArtist {
            id: String::new(),
            name: track.display_artist.clone(),
            role: Some("main".to_owned()),
        })
        .into_iter()
        .collect();
    let src_entry = UnifiedSource {
        id: track.id.as_str().to_owned(),
        source: source.clone(),
        source_name: source_name.clone(),
        delivery,
        quality: quality.clone(),
        playable,
        is_preview: false,
        in_library,
        is_favorite,
        art_id: art_id.clone(),
        duration_ms,
        match_method: None,
    };
    UnifiedSearchItem {
        id: track.id.as_str().to_owned(),
        source,
        source_name,
        kind: EntityKind::Track,
        title: track.title.clone(),
        artists,
        album_ref: Some(track.album_id.as_str().to_owned()),
        album_name: (!track.album.is_empty()).then(|| track.album.clone()),
        duration_ms,
        isrc: track.isrc.first().cloned(),
        art_id,
        explicit: None,
        track_number: track.track_number,
        disc_number: track.disc_number,
        year: track.year,
        delivery,
        playable,
        quality,
        in_library,
        is_favorite,
        library_track_id: in_library.then(|| track.id.as_str().to_owned()),
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
        sources: vec![src_entry],
    }
}

fn derive_track_quality(track: &Track, in_library: bool, playable: bool) -> SourceQuality {
    if !playable {
        return SourceQuality {
            tier: QualityTier::CatalogOnly,
            score: 0,
            label: "Catalog".to_owned(),
            ..SourceQuality::default()
        };
    }
    let codec_raw = track
        .codec
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&track.suffix)
        .to_ascii_lowercase();
    let lossless = LOSSLESS_EXTS.contains(&codec_raw.as_str());
    if lossless {
        let tag = match codec_raw.as_str() {
            "alac" => "ALAC",
            "wav" => "WAV",
            _ => "FLAC",
        };
        let label = match (track.bit_depth, track.sample_rate) {
            (Some(d), Some(r)) if (d >= 24 || r >= 88_200) && r >= 1_000 => {
                format!("{tag} {d}/{}", r / 1_000)
            }
            _ => tag.to_owned(),
        };
        let (tier, score) = if in_library {
            (QualityTier::LocalLossless, 616_044)
        } else {
            (QualityTier::RemoteLossless, 550_000)
        };
        return SourceQuality {
            tier,
            score,
            label,
            codec: Some(codec_raw),
            bitrate_kbps: track.bitrate_kbps,
            sample_rate_hz: track.sample_rate,
            bit_depth: track.bit_depth,
            lossless: true,
        };
    }
    let kbps = track.bitrate_kbps;
    let label = match (codec_raw.as_str(), kbps) {
        ("opus", Some(k)) if !(128..256).contains(&k) => format!("OPUS {k}"),
        ("opus", _) => "OPUS".to_owned(),
        ("aac" | "m4a", Some(k)) if k > 0 => format!("AAC {k}"),
        (_, Some(k)) if k > 0 => format!("{k}k"),
        (other, _) if !other.is_empty() => other.to_ascii_uppercase(),
        _ => String::new(),
    };
    let tier = match kbps.unwrap_or(160) {
        k if k >= 256
            && matches!(
                codec_raw.as_str(),
                "opus" | "aac" | "m4a" | "vorbis" | "ogg"
            ) =>
        {
            QualityTier::LossyHigh
        }
        k if k >= 256 => QualityTier::LossyMp3High,
        k if k >= 144 => QualityTier::LossyStandard,
        _ => QualityTier::LossyLow,
    };
    SourceQuality {
        tier,
        score: u32::from(tier.rank()) * 100_000 + kbps.unwrap_or(160).min(999),
        label,
        codec: (!codec_raw.is_empty()).then_some(codec_raw),
        bitrate_kbps: kbps,
        ..SourceQuality::default()
    }
}
