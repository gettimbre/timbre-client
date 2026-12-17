//! Behavioral tests for Tier-0 unified search instant local/favorites
//! projection, seamless deduplicated merge, and monochrome source labels.

use std::collections::{HashMap, HashSet};
use timbre_client_core::{
    SearchEntry, SearchIndex, build_instant_local_hits, compact_source_indicator,
    merge_unified_results, short_source_name,
};
use timbre_client_kernel::{
    AlbumId, ArtId, Delivery, EntityKind, EntityMetadata, ProviderArtist, QualityTier, ReplayGain,
    SourceQuality, Track, TrackId, UnifiedSearchItem, UnifiedSource,
};

fn make_track(
    id: &str,
    title: &str,
    artist: &str,
    codec: Option<&str>,
    kbps: Option<u32>,
    isrc: Option<&str>,
    duration_ms: u64,
) -> Option<Track> {
    Some(Track {
        id: TrackId::new(id).ok()?,
        title: title.to_owned(),
        sort_name: None,
        album_id: AlbumId::new("al-1").ok()?,
        album: "Album".to_owned(),
        display_artist: artist.to_owned(),
        display_album_artist: artist.to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: isrc.map(str::to_owned).into_iter().collect(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: ArtId::new("art-1").ok(),
        duration_ms,
        size: 10_000_000,
        bitrate_kbps: kbps,
        sample_rate: Some(44_100),
        channels: Some(2),
        bit_depth: (codec == Some("flac")).then_some(16),
        suffix: codec.unwrap_or("mp3").to_owned(),
        container: codec.map(str::to_owned),
        codec: codec.map(str::to_owned),
        validator: None,
        created_at_ms: 1,
    })
}

fn server_item(
    id: &str,
    source: (&str, &str),
    title: &str,
    artist: &str,
    quality: (QualityTier, &str),
    sources: Vec<UnifiedSource>,
) -> UnifiedSearchItem {
    let (source_id, source_name) = source;
    let (tier, label) = quality;
    UnifiedSearchItem {
        id: id.to_owned(),
        source: source_id.to_owned(),
        source_name: source_name.to_owned(),
        kind: EntityKind::Track,
        title: title.to_owned(),
        artists: vec![ProviderArtist {
            id: format!("{source_id}~a1"),
            name: artist.to_owned(),
            role: Some("main".to_owned()),
        }],
        album_ref: None,
        album_name: Some("Album".to_owned()),
        duration_ms: Some(210_000),
        isrc: None,
        art_id: None,
        explicit: None,
        track_number: None,
        disc_number: None,
        year: Some(2024),
        delivery: Delivery::Bytes,
        playable: tier != QualityTier::CatalogOnly,
        quality: SourceQuality {
            tier,
            score: u32::from(tier.rank()) * 100_000,
            label: label.to_owned(),
            lossless: tier.is_lossless(),
            ..SourceQuality::default()
        },
        in_library: source_id == "library",
        is_favorite: false,
        library_track_id: (source_id == "library").then(|| id.to_owned()),
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
        sources,
    }
}

fn source_entry(id: &str, source: &str, name: &str, label: &str, playable: bool) -> UnifiedSource {
    UnifiedSource {
        id: id.to_owned(),
        source: source.to_owned(),
        source_name: name.to_owned(),
        delivery: if playable {
            Delivery::Bytes
        } else {
            Delivery::ClientDrm
        },
        quality: SourceQuality {
            tier: if playable {
                QualityTier::LossyMp3High
            } else {
                QualityTier::CatalogOnly
            },
            score: if playable { 300_320 } else { 0 },
            label: label.to_owned(),
            ..SourceQuality::default()
        },
        playable,
        is_preview: false,
        in_library: source == "library",
        is_favorite: false,
        art_id: None,
        duration_ms: Some(210_000),
        match_method: None,
    }
}

#[test]
fn instant_local_hits_rank_favorites_before_library_and_merge_without_duplicates() {
    let lib_flac = make_track(
        "tr-lib-1",
        "Starlight",
        "Muse",
        Some("flac"),
        None,
        Some("GBAAA0600001"),
        240_000,
    )
    .expect("lib flac fixture");
    let fav_remote = make_track(
        "yandex~fav1",
        "Starlight Acoustic",
        "Muse",
        Some("mp3"),
        Some(320),
        None,
        215_000,
    )
    .expect("fav remote fixture");
    let tracks = vec![lib_flac.clone()];
    let mut track_index = HashMap::new();
    track_index.insert(lib_flac.id.clone(), 0);
    let fav_tracks = vec![fav_remote.clone()];
    let mut fav_ids = HashSet::new();
    fav_ids.insert(fav_remote.id.clone());
    let search_index = SearchIndex::new(vec![SearchEntry::new(
        lib_flac.id.clone(),
        &lib_flac.title,
        &lib_flac.display_artist,
        &lib_flac.album,
    )]);

    let instant = build_instant_local_hits(
        "starlight",
        &tracks,
        &track_index,
        &fav_tracks,
        &fav_ids,
        &HashMap::new(),
        &[],
        &search_index,
        20,
    );
    assert_eq!(instant.len(), 2);
    assert_eq!(instant[0].id, "yandex~fav1");
    assert!(instant[0].is_favorite);
    assert_eq!(instant[1].id, "tr-lib-1");
    assert!(instant[1].in_library);
    assert_eq!(instant[1].quality.label, "FLAC");

    // Server returns deduplicated Starlight (matched to tr-lib-1 + TIDAL + Yandex)
    // plus a new remote-only track. Merge must upgrade tr-lib-1 in place with zero duplicates.
    let mut upgraded_lib = server_item(
        "tr-lib-1",
        ("library", "Library"),
        "Starlight",
        "Muse",
        (QualityTier::LocalLossless, "FLAC"),
        vec![
            source_entry("tr-lib-1", "library", "Library", "FLAC", true),
            source_entry("tidal~1", "tidal", "TIDAL", "FLAC", true),
            source_entry("yandex~1", "yandex", "Yandex Music", "320k", true),
        ],
    );
    upgraded_lib.in_library = true;
    upgraded_lib.library_track_id = Some("tr-lib-1".to_owned());

    let remote_new = server_item(
        "yandex~99",
        ("yandex", "Yandex Music"),
        "Starlight (Club Mix)",
        "Other DJ",
        (QualityTier::LossyMp3High, "320k"),
        vec![
            source_entry("yandex~99", "yandex", "Yandex Music", "320k", true),
            source_entry("ytm~99", "ytm", "YouTube Music", "OPUS", true),
            source_entry("sc~99", "soundcloud", "SoundCloud", "128k", true),
        ],
    );

    let merged = merge_unified_results(&instant, vec![upgraded_lib, remote_new]);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].id, "yandex~fav1");
    assert!(merged[0].is_favorite);
    assert_eq!(merged[1].id, "tr-lib-1");
    assert_eq!(merged[1].sources.len(), 3);
    assert_eq!(compact_source_indicator(&merged[1]), "Library \u{00b7} +2");
    assert_eq!(merged[2].id, "yandex~99");
    assert_eq!(compact_source_indicator(&merged[2]), "Yandex \u{00b7} +2");
    assert_eq!(short_source_name("ytm", "YouTube Music"), "YouTube");
}
