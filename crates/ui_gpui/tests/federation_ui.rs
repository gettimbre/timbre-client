//! Behavioral tests for federated sources UI state, dynamic track availability,
//! provider-link input focus hygiene, relink toast deduplication, and DRM auto-skip bounds.

use std::time::{Duration, Instant};
use timbre_client_core::RecoveryAction;
use timbre_client_kernel::{
    AuthMode, ClientFailure, Delivery, EntityKind, FailureCode, LinkStart, ProviderAuthKind,
    ProviderHealth, ProviderItem, ProviderStatus, RecoveryKind, ServerId, TrackId, Unavailability,
};
use timbre_ui_gpui::app::state::{
    ActiveLinkFlow, AppViewState, ConnectionState, RELINK_TOAST_COOLDOWN, Route, SearchScope,
    SourcesUiState,
};
use timbre_ui_gpui::host::SavedServer;

const TEST_PROVIDER_AUTH: FailureCode = FailureCode::new("ui.test_provider_relink");
const TEST_CLIENT_DRM: FailureCode = FailureCode::new("ui.test_client_drm");

fn sample_provider(id: &str, health: ProviderHealth, linked: bool) -> ProviderStatus {
    ProviderStatus {
        id: id.to_owned(),
        display_name: "Fixture Source".to_owned(),
        version: "0.2.0".to_owned(),
        auth_kind: ProviderAuthKind::OAuthPkce,
        deliveries: vec![Delivery::Bytes, Delivery::Timed, Delivery::ClientDrm],
        supports_search: true,
        supports_collections: true,
        health,
        health_state: timbre_client_kernel::ProviderHealthState::Healthy,
        degraded_reason: None,
        retry_after_secs: None,
        account_linked: linked,
        account_display: linked.then(|| "listener@example".to_owned()),
        capabilities: Vec::new(),
        account_optional: false,
        setup: timbre_client_kernel::ProviderSetup::default(),
    }
}

fn sample_item(id: &str, delivery: Delivery) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        kind: EntityKind::Track,
        title: "Remote Song".to_owned(),
        artists: Vec::new(),
        album_ref: None,
        album_name: Some("Remote Album".to_owned()),
        duration_ms: Some(180_000),
        isrc: None,
        art_id: Some("pa~0123456789abcdef0123456789abcdef".to_owned()),
        explicit: None,
        track_number: None,
        disc_number: None,
        year: None,
        delivery,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: timbre_client_kernel::EntityMetadata::default(),
    }
}

#[test]
fn track_availability_recomputes_dynamically_from_live_providers_and_tombstones() {
    let mut sources = SourcesUiState::default();
    let local_id = TrackId::new("tr-local-1").expect("local track id");
    let remote_id = TrackId::new("fixture~t1").expect("remote track id");
    let drm_id = TrackId::new("fixture~drm1").expect("drm track id");

    assert_eq!(sources.track_availability(&local_id), None);
    assert_eq!(sources.provider_badge_label(&local_id), None);

    let mut entity = sample_item("fixture~t1", Delivery::Timed).to_federated_entity();
    entity.unavailable = Some(Unavailability::NoAccount);
    sources.upsert_entity(entity);
    sources.upsert_entity(sample_item("fixture~drm1", Delivery::ClientDrm).to_federated_entity());

    // Linked + Ready clears stale persisted NoAccount; DRM remains DrmUnsupported.
    sources.providers = vec![sample_provider("fixture", ProviderHealth::Ready, true)];
    assert_eq!(sources.track_availability(&remote_id), None);
    assert_eq!(
        sources.track_availability(&drm_id),
        Some(Unavailability::DrmUnsupported)
    );
    assert_eq!(
        sources.provider_badge_label(&remote_id).as_deref(),
        Some("Fixture Source")
    );

    // Unlinking flips live availability immediately to NoAccount without touching storage.
    sources.providers[0].account_linked = false;
    assert_eq!(
        sources.track_availability(&remote_id),
        Some(Unavailability::NoAccount)
    );

    // Degraded provider reports ProviderDegraded even while linked.
    sources.providers[0].account_linked = true;
    sources.providers[0].health = ProviderHealth::Degraded;
    assert_eq!(
        sources.track_availability(&remote_id),
        Some(Unavailability::ProviderDegraded)
    );

    // Tombstoned (missing from entities_by_id) falls back to NotFound when linked
    // and NoAccount when unlinked.
    sources.entities_by_id.remove("fixture~t1");
    sources.providers[0].health = ProviderHealth::Ready;
    assert_eq!(
        sources.track_availability(&remote_id),
        Some(Unavailability::NotFound)
    );
    sources.providers[0].account_linked = false;
    assert_eq!(
        sources.track_availability(&remote_id),
        Some(Unavailability::NoAccount)
    );
}

#[test]
fn stranded_link_input_focus_tracks_sources_route_and_link_kind() {
    let mut state = AppViewState {
        connection: ConnectionState {
            connected_server: Some(SavedServer {
                server_id: ServerId::new("srv-1").expect("server id"),
                name: "Home".to_owned(),
                base_url: "https://127.0.0.1:4533".to_owned(),
                auth_mode: AuthMode::ApiKey,
                username: Some("listener".to_owned()),
            }),
            ..ConnectionState::default()
        },
        route: Route::Sources,
        ..AppViewState::default()
    };

    // No active link flow: focused input is stranded.
    assert!(!state.has_stranded_link_input_focus(false));
    assert!(state.has_stranded_link_input_focus(true));

    // OAuthUrl mounts the input -> not stranded on Route::Sources.
    state.sources.active_link = Some(ActiveLinkFlow {
        provider_id: "fixture".to_owned(),
        display_name: "Fixture".to_owned(),
        start: LinkStart::OAuthUrl {
            url: "https://auth.example/authorize".to_owned(),
            state: "st-1".to_owned(),
        },
        submitting: false,
        error: None,
        copied_until: None,
    });
    assert!(!state.has_stranded_link_input_focus(true));

    // Navigating away or opening settings strands focus immediately.
    state.route = Route::Albums { detail: None };
    assert!(state.has_stranded_link_input_focus(true));
    state.route = Route::Sources;
    state.settings_open = true;
    assert!(state.has_stranded_link_input_focus(true));
    state.settings_open = false;

    // DeviceCode does not mount the text input -> focus would be stranded.
    state.sources.active_link = Some(ActiveLinkFlow {
        provider_id: "fixture".to_owned(),
        display_name: "Fixture".to_owned(),
        start: LinkStart::DeviceCode {
            verification_url: "https://auth.example/device".to_owned(),
            user_code: "ABCD-1234".to_owned(),
            expires_in_secs: 600,
            poll_token: "poll-1".to_owned(),
        },
        submitting: false,
        error: None,
        copied_until: None,
    });
    assert!(state.has_stranded_link_input_focus(true));
}

#[test]
fn relink_toast_dedupes_bursts_and_provider_auth_never_drops_timbre_session() {
    let mut state = AppViewState {
        connection: ConnectionState {
            connected_server: Some(SavedServer {
                server_id: ServerId::new("srv-1").expect("server id"),
                name: "Home".to_owned(),
                base_url: "https://127.0.0.1:4533".to_owned(),
                auth_mode: AuthMode::ApiKey,
                username: Some("listener".to_owned()),
            }),
            ..ConnectionState::default()
        },
        ..AppViewState::default()
    };

    let t0 = Instant::now();
    assert!(state.sources.should_show_relink_toast(t0));
    assert!(
        !state
            .sources
            .should_show_relink_toast(t0 + Duration::from_secs(1))
    );
    assert!(
        state
            .sources
            .should_show_relink_toast(t0 + RELINK_TOAST_COOLDOWN)
    );

    let auth_err = ClientFailure::new(
        TEST_PROVIDER_AUTH,
        RecoveryKind::ProviderAuthRequired,
        "Reconnect source account.",
    );
    state.apply_failure(&auth_err, "https://127.0.0.1:4533");
    assert!(state.connection.connected_server.is_some());
    assert!(state.recovery.full_page.is_none());
    let toast = state
        .recovery
        .toast
        .as_ref()
        .expect("relink failure shows toast");
    assert!(toast.actions.contains(&RecoveryAction::OpenSources));
    assert!(toast.actions.contains(&RecoveryAction::Dismiss));
    assert!(state.recovery.toast_motion.is_active());

    state.clear_toast();
    assert!(!state.recovery.toast_motion.is_active());

    state.reduce_motion = true;
    let drm_err = ClientFailure::new(
        TEST_CLIENT_DRM,
        RecoveryKind::ClientDrm,
        "DRM track requires client decryption.",
    );
    state.apply_failure(&drm_err, "https://127.0.0.1:4533");
    assert!(state.recovery.full_page.is_none());
    assert!(state.recovery.toast.is_some());
    assert!(!state.recovery.toast_motion.is_active());
}

#[test]
fn drm_skip_budget_bounds_auto_skip_and_reconcile_clears_removed_providers() {
    let mut sources = SourcesUiState {
        providers: vec![sample_provider("fixture", ProviderHealth::Ready, true)],
        search_scope: SearchScope::Provider("fixture".to_owned()),
        selected_provider: Some("fixture".to_owned()),
        ..SourcesUiState::default()
    };

    // 3-track all-DRM queue allows at most 2 skips before stopping cleanly.
    assert!(sources.consume_drm_skip(3));
    assert!(sources.consume_drm_skip(3));
    assert!(!sources.consume_drm_skip(3));
    assert!(!sources.consume_drm_skip(1));
    sources.reset_drm_skip_budget();
    assert!(sources.consume_drm_skip(2));

    // Removing the provider resets search scope back to Library and clears selection.
    sources.providers.clear();
    sources.reconcile_with_providers();
    assert_eq!(sources.search_scope, SearchScope::Library);
    assert!(sources.selected_provider.is_none());
}

#[test]
fn playback_source_pill_names_fallbacks_and_hides_the_requested_source() {
    let sources = SourcesUiState {
        providers: vec![sample_provider("beta", ProviderHealth::Ready, true)],
        ..SourcesUiState::default()
    };
    let remote = TrackId::new("alpha~t.1").unwrap();
    let local = TrackId::new("tr-1").unwrap();

    assert_eq!(
        sources.playback_source_label(&remote, "beta").as_deref(),
        Some("via Fixture Source")
    );
    assert_eq!(
        sources.playback_source_label(&remote, "gamma").as_deref(),
        Some("via gamma")
    );
    assert_eq!(
        sources.playback_source_label(&remote, "library").as_deref(),
        Some("from Library")
    );
    assert_eq!(sources.playback_source_label(&remote, "alpha"), None);
    assert_eq!(sources.playback_source_label(&local, "library"), None);
    assert_eq!(sources.playback_source_label(&remote, " "), None);
}

#[test]
fn long_account_ids_keep_both_ends() {
    use timbre_ui_gpui::app::state::format_meta::shorten_middle;
    assert_eq!(shorten_middle("listener", 18), "listener");
    let short = shorten_middle("316xl5ov2ivd32yhuevld57alrme", 18);
    assert_eq!(short.chars().count(), 18);
    assert!(short.starts_with("316xl5ov2") && short.ends_with("57alrme"));
}
