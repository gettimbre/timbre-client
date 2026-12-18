//! Behavioral tests for unified search UI state: default `All` scope,
//! latest-wins sequencing, inline source picker toggling, ordered playback
//! fallback chains, and provider reconciliation.

use std::time::Instant;
use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, ProviderArtist, ProviderAuthKind, ProviderHealth,
    ProviderSetup, ProviderStatus, QualityTier, SourceQuality, TrackId, UnifiedSearchItem,
    UnifiedSearchResponse, UnifiedSource,
};
use timbre_ui_gpui::app::state::{SearchScope, SourcesUiState};

fn provider(id: &str) -> ProviderStatus {
    ProviderStatus {
        id: id.to_owned(),
        display_name: id.to_owned(),
        version: "0.1.0".to_owned(),
        auth_kind: ProviderAuthKind::None,
        deliveries: vec![Delivery::Bytes],
        supports_search: true,
        supports_collections: false,
        health: ProviderHealth::Ready,
        health_state: timbre_client_kernel::ProviderHealthState::Healthy,
        degraded_reason: None,
        retry_after_secs: None,
        account_linked: false,
        account_display: None,
        capabilities: vec!["search".to_owned()],
        account_optional: true,
        setup: ProviderSetup::default(),
    }
}

fn unified_item() -> UnifiedSearchItem {
    let make_src = |id: &str, src: &str, label: &str, playable: bool| UnifiedSource {
        id: id.to_owned(),
        source: src.to_owned(),
        source_name: src.to_owned(),
        delivery: if playable {
            Delivery::Bytes
        } else {
            Delivery::ClientDrm
        },
        quality: SourceQuality {
            tier: if playable {
                QualityTier::RemoteLossless
            } else {
                QualityTier::CatalogOnly
            },
            score: if playable { 550_000 } else { 0 },
            label: label.to_owned(),
            lossless: playable && label == "FLAC",
            ..SourceQuality::default()
        },
        playable,
        is_preview: false,
        in_library: false,
        is_favorite: false,
        art_id: None,
        duration_ms: Some(200_000),
        match_method: None,
    };
    UnifiedSearchItem {
        id: "tidal~1".to_owned(),
        source: "tidal".to_owned(),
        source_name: "TIDAL".to_owned(),
        kind: EntityKind::Track,
        title: "Night Drive".to_owned(),
        artists: vec![ProviderArtist {
            id: "tidal~a".to_owned(),
            name: "Echo Unit".to_owned(),
            role: Some("main".to_owned()),
        }],
        album_ref: None,
        album_name: Some("Nocturne".to_owned()),
        duration_ms: Some(200_000),
        isrc: None,
        art_id: None,
        explicit: None,
        track_number: None,
        disc_number: None,
        year: Some(2024),
        delivery: Delivery::Bytes,
        playable: true,
        quality: SourceQuality {
            tier: QualityTier::RemoteLossless,
            score: 550_000,
            label: "FLAC".to_owned(),
            lossless: true,
            ..SourceQuality::default()
        },
        in_library: false,
        is_favorite: false,
        library_track_id: None,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
        sources: vec![
            make_src("tidal~1", "tidal", "FLAC", true),
            make_src("yandex~1", "yandex", "320k", true),
            make_src("ytm~1", "ytm", "OPUS", true),
            make_src("spotify~1", "spotify", "Catalog", false),
        ],
    }
}

#[test]
fn unified_search_defaults_to_all_enforces_latest_wins_and_fallback_chain() {
    let mut sources = SourcesUiState::default();
    assert_eq!(sources.search_scope, SearchScope::All);

    let now = Instant::now();
    let seq1 = sources.unified.begin_request("night".to_owned(), now);
    let seq2 = sources.unified.begin_request("night drive".to_owned(), now);
    assert!(sources.unified.loading);

    let stale = UnifiedSearchResponse {
        query: "night".to_owned(),
        scope: "all".to_owned(),
        items: Vec::new(),
        sources: Vec::new(),
        degraded: None,
        elapsed_ms: 50,
    };
    assert!(!sources.unified.apply_response(seq1, stale));
    assert!(sources.unified.loading);

    let item = unified_item();
    let fresh = UnifiedSearchResponse {
        query: "night drive".to_owned(),
        scope: "all".to_owned(),
        items: vec![item.clone()],
        sources: Vec::new(),
        degraded: Some("SoundCloud timed out".to_owned()),
        elapsed_ms: 95,
    };
    assert!(sources.unified.apply_response(seq2, fresh));
    assert!(!sources.unified.loading);
    assert_eq!(sources.unified.items.len(), 1);
    assert_eq!(
        sources.unified.degraded.as_deref(),
        Some("SoundCloud timed out")
    );

    // Inline source switcher toggles cleanly per item id.
    sources.unified.toggle_source_picker("tidal~1");
    assert_eq!(
        sources.unified.expanded_source_picker.as_deref(),
        Some("tidal~1")
    );
    sources.unified.toggle_source_picker("tidal~1");
    assert_eq!(sources.unified.expanded_source_picker, None);

    // Ordered playable fallback chain skips non-playable catalog-only entries.
    let alts = item.playable_alternatives("tidal~1");
    assert_eq!(alts.len(), 2);
    assert_eq!(alts[0].id.as_str(), "yandex~1");
    assert_eq!(alts[1].id.as_str(), "ytm~1");

    let primary_id = TrackId::new("tidal~1").expect("id");
    sources
        .unified
        .set_playback_fallbacks(primary_id.clone(), alts);
    let first_fb = sources
        .unified
        .take_next_playback_fallback(&primary_id)
        .expect("yandex fallback");
    assert_eq!(first_fb.id.as_str(), "yandex~1");
    let second_fb = sources
        .unified
        .take_next_playback_fallback(&first_fb.id)
        .expect("ytm fallback");
    assert_eq!(second_fb.id.as_str(), "ytm~1");
    assert!(
        sources
            .unified
            .take_next_playback_fallback(&second_fb.id)
            .is_none()
    );
}

#[test]
fn reconcile_returns_to_all_when_other_providers_remain_and_library_when_empty() {
    let mut sources = SourcesUiState {
        providers: vec![provider("yandex"), provider("tidal")],
        search_scope: SearchScope::Provider("tidal".to_owned()),
        ..SourcesUiState::default()
    };
    sources.providers.retain(|p| p.id != "tidal");
    sources.reconcile_with_providers();
    assert_eq!(sources.search_scope, SearchScope::All);

    sources.search_scope = SearchScope::Provider("yandex".to_owned());
    sources.providers.clear();
    sources.reconcile_with_providers();
    assert_eq!(sources.search_scope, SearchScope::Library);
}
