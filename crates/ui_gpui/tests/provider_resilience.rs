//! Regression tests for provider health resilience in the desktop UI:
//! - Standalone `local` / online Smart Source Fallback must never mark remote
//!   tracks (e.g. `yandex` Favorites) with a red `Offline` chip when another
//!   healthy fallback-capable provider (e.g. `soundcloud`) is online.
//! - Red `Offline` appears ONLY when genuinely offline without a local download,
//!   or when every eligible provider is unavailable and the track is not
//!   actively playing from fallback or server `stream_cache`.
//! - Speculative N+1 gapless prefetch silently skips degraded/dead providers.

use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, EntitySourceLink, ProviderAuthKind, ProviderHealth,
    ProviderHealthState, ProviderItem, ProviderSetup, ProviderStatus, TrackId, Unavailability,
};
use timbre_ui_gpui::app::state::{AppViewState, SourcesUiState};

fn make_provider(
    id: &str,
    health: ProviderHealth,
    health_state: ProviderHealthState,
    linked: bool,
    account_optional: bool,
) -> ProviderStatus {
    ProviderStatus {
        id: id.to_owned(),
        display_name: id.to_owned(),
        version: "0.1.7".to_owned(),
        auth_kind: if account_optional {
            ProviderAuthKind::None
        } else {
            ProviderAuthKind::Cookies
        },
        deliveries: vec![Delivery::Bytes, Delivery::Timed],
        supports_search: true,
        supports_collections: true,
        health,
        health_state,
        degraded_reason: None,
        retry_after_secs: None,
        account_linked: linked,
        account_display: linked.then(|| "listener".to_owned()),
        capabilities: Vec::new(),
        account_optional,
        setup: ProviderSetup::default(),
    }
}

fn make_entity(id: &str) -> timbre_client_kernel::FederatedEntity {
    ProviderItem {
        id: id.to_owned(),
        kind: EntityKind::Track,
        title: "a&t".to_owned(),
        artists: Vec::new(),
        album_ref: None,
        album_name: Some("i am > i was".to_owned()),
        duration_ms: Some(211_000),
        isrc: None,
        art_id: None,
        explicit: None,
        track_number: None,
        disc_number: None,
        year: None,
        delivery: Delivery::Bytes,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
    }
    .to_federated_entity()
}

#[test]
fn standalone_online_tracks_do_not_show_red_offline_when_fallback_provider_is_healthy() {
    let mut state = AppViewState::default();
    let track_a = TrackId::new("yandex~at").unwrap();
    let track_b = TrackId::new("yandex~proem").unwrap();
    state.sources.upsert_entity(make_entity("yandex~at"));
    state.sources.upsert_entity(make_entity("yandex~proem"));

    // Case 1: Standalone `local` mode where `yandex` is missing/not configured,
    // while `soundcloud` is online & healthy for Smart Source Fallback.
    state.connection.offline_mode = false;
    state.sources.providers = vec![make_provider(
        "soundcloud",
        ProviderHealth::Ready,
        ProviderHealthState::Healthy,
        false,
        true,
    )];
    assert_eq!(state.track_row_unavailability(&track_a, true), None);
    assert_eq!(state.track_row_unavailability(&track_b, false), None);

    // Case 2: `yandex` is present but Disabled / Failed / Degraded / Unlinked,
    // while `soundcloud` is still online & healthy.
    for (health, linked) in [
        (ProviderHealth::Disabled, false),
        (ProviderHealth::Failed, true),
        (ProviderHealth::Degraded, true),
        (ProviderHealth::Ready, false),
    ] {
        state.sources.providers = vec![
            make_provider(
                "yandex",
                health,
                ProviderHealthState::Healthy,
                linked,
                false,
            ),
            make_provider(
                "soundcloud",
                ProviderHealth::Ready,
                ProviderHealthState::Healthy,
                false,
                true,
            ),
        ];
        assert_eq!(
            state.track_row_unavailability(&track_a, true),
            None,
            "playing track must never be marked Offline (health={health:?}, linked={linked})"
        );
        assert_eq!(
            state.track_row_unavailability(&track_b, false),
            None,
            "fallback-playable track must not show red Offline (health={health:?}, linked={linked})"
        );
    }

    // Case 3: Every provider is down/degraded (no fallback provider available).
    // Non-playing track shows `Offline` (`ProviderDegraded`), while an actively
    // playing track (e.g. served from server `stream_cache`) is never dimmed.
    state.sources.providers = vec![
        make_provider(
            "yandex",
            ProviderHealth::Failed,
            ProviderHealthState::Degraded,
            true,
            false,
        ),
        make_provider(
            "soundcloud",
            ProviderHealth::Ready,
            ProviderHealthState::IpBlocked,
            false,
            true,
        ),
    ];
    assert_eq!(
        state.track_row_unavailability(&track_b, false),
        Some(Unavailability::ProviderDegraded)
    );
    assert_eq!(state.track_row_unavailability(&track_a, true), None);

    // Case 4: Real client offline mode marks uncached tracks Offline and keeps
    // downloaded offline tracks playable.
    state.connection.offline_mode = true;
    state.catalog.offline_track_ids.insert(track_a.clone());
    assert_eq!(state.track_row_unavailability(&track_a, false), None);
    assert_eq!(
        state.track_row_unavailability(&track_b, false),
        Some(Unavailability::ProviderDegraded)
    );
}

#[test]
fn gapless_prefetch_silently_skips_degraded_and_auth_expired_sources_only() {
    let mut sources = SourcesUiState {
        providers: vec![
            make_provider(
                "sc",
                ProviderHealth::Ready,
                ProviderHealthState::Healthy,
                true,
                false,
            ),
            make_provider(
                "ytm",
                ProviderHealth::Ready,
                ProviderHealthState::AuthExpired,
                true,
                false,
            ),
            make_provider(
                "qobuz",
                ProviderHealth::Ready,
                ProviderHealthState::IpBlocked,
                true,
                false,
            ),
            make_provider(
                "yandex",
                ProviderHealth::Ready,
                ProviderHealthState::Degraded,
                true,
                false,
            ),
            make_provider(
                "tidal",
                ProviderHealth::Ready,
                ProviderHealthState::Healthy,
                false,
                false,
            ),
        ],
        ..SourcesUiState::default()
    };

    let local = TrackId::new("tr-1").unwrap();
    let sc_track = TrackId::new("sc~10").unwrap();
    let ytm_track = TrackId::new("ytm~abc").unwrap();
    let qobuz_track = TrackId::new("qobuz~42").unwrap();
    let yandex_track = TrackId::new("yandex~99").unwrap();
    let tidal_track = TrackId::new("tidal~7").unwrap();

    // Local, offline-cached, and healthy providers continue preloading normally.
    assert!(!sources.should_skip_prefetch(&local, false));
    assert!(!sources.should_skip_prefetch(&sc_track, false));
    assert!(!sources.should_skip_prefetch(&ytm_track, true));

    // Auth-expired, IP-blocked, degraded, and unlinked sources are silently skipped.
    assert!(sources.should_skip_prefetch(&ytm_track, false));
    assert!(sources.should_skip_prefetch(&qobuz_track, false));
    assert!(sources.should_skip_prefetch(&yandex_track, false));
    assert!(sources.should_skip_prefetch(&tidal_track, false));

    // A remote track with a strong linked local library copy still preloads normally.
    let mut linked = make_entity("ytm~abc");
    linked.sources.push(EntitySourceLink {
        source: "local".to_owned(),
        native: "tr-local-1".to_owned(),
        delivery: Delivery::Bytes,
        origin: "isrc".to_owned(),
        confidence: 100,
        quality_hint: None,
    });
    sources.upsert_entity(linked);
    assert!(!sources.should_skip_prefetch(&ytm_track, false));
}

#[test]
fn entities_by_id_is_capped_with_fifo_eviction() {
    use timbre_ui_gpui::app::state::sources::MAX_ENTITIES;
    let mut sources = SourcesUiState::default();
    for i in 0..(MAX_ENTITIES + 5) {
        sources.upsert_entity(make_entity(&format!("ytm~{i}")));
    }
    assert_eq!(sources.entities_by_id.len(), MAX_ENTITIES);
    assert!(!sources.entities_by_id.contains_key("ytm~0"));
    assert!(!sources.entities_by_id.contains_key("ytm~4"));
    assert!(sources.entities_by_id.contains_key("ytm~5"));
    let latest = format!("ytm~{}", MAX_ENTITIES + 4);
    assert!(sources.entities_by_id.contains_key(&latest));
    // Updating an existing entry must not evict another entry.
    sources.upsert_entity(make_entity("ytm~5"));
    assert_eq!(sources.entities_by_id.len(), MAX_ENTITIES);
    assert!(sources.entities_by_id.contains_key("ytm~6"));

    // A snapshot that did not fit says nothing about the track itself.
    let evicted = TrackId::new("ytm~0").expect("track id");
    sources.providers = vec![make_provider(
        "ytm",
        ProviderHealth::Ready,
        ProviderHealthState::Healthy,
        true,
        false,
    )];
    assert_eq!(sources.track_availability(&evicted), None);
}
