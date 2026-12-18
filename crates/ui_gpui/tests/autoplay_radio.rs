//! Behavioral tests for Autoplay state (`AutoplayState`), Smart Source
//! Resolver queue badges, and personal "My wave" provider readiness.

use timbre_client_kernel::{
    AutoRadioTrack, Delivery, ProviderAuthKind, ProviderHealth, ProviderSetup, ProviderStatus,
    TrackId,
};
use timbre_ui_gpui::app::state::remote::{
    AUTOPLAY_RECENT_CAP, AutoplayState, preferred_wave_provider, provider_personal_wave_ready,
};

fn provider(id: &str, capabilities: &[&str]) -> ProviderStatus {
    ProviderStatus {
        id: id.to_owned(),
        display_name: "Fixture Source".to_owned(),
        version: "0.2.0".to_owned(),
        auth_kind: ProviderAuthKind::OAuthPkce,
        deliveries: vec![Delivery::Bytes, Delivery::Timed],
        supports_search: true,
        supports_collections: true,
        health: ProviderHealth::Ready,
        health_state: timbre_client_kernel::ProviderHealthState::Healthy,
        degraded_reason: None,
        retry_after_secs: None,
        account_linked: true,
        account_display: None,
        capabilities: capabilities.iter().map(|c| (*c).to_owned()).collect(),
        account_optional: false,
        setup: ProviderSetup::default(),
    }
}

fn auto_track(id: &str, discovery: &str, resolved: Option<&str>) -> AutoRadioTrack {
    AutoRadioTrack {
        id: id.to_owned(),
        title: format!("Auto {id}"),
        artists: Vec::new(),
        album_ref: None,
        album_name: None,
        duration_ms: Some(180_000),
        isrc: None,
        art_id: None,
        explicit: None,
        year: None,
        discovery_source: discovery.to_owned(),
        resolved_source: resolved.map(str::to_owned),
    }
}

#[test]
fn personal_wave_requires_linked_account_even_when_provider_is_account_optional() {
    let mut yandex = provider("yandex", &["search", "station"]);
    yandex.account_optional = true;
    yandex.account_linked = false;
    assert!(!yandex.needs_link());
    assert!(
        !provider_personal_wave_ready(&yandex),
        "unlinked account_optional provider must not offer personal My wave"
    );

    let mut other = provider("ytm", &["search", "station"]);
    other.account_linked = true;
    assert_eq!(
        preferred_wave_provider(&[yandex.clone(), other.clone()]).map(|p| p.id.as_str()),
        Some("ytm")
    );

    yandex.account_linked = true;
    assert!(provider_personal_wave_ready(&yandex));
    assert_eq!(
        preferred_wave_provider(&[other, yandex]).map(|p| p.id.as_str()),
        Some("yandex"),
        "linked Yandex Music is preferred for My wave when available"
    );
}

#[test]
fn autoplay_state_deduplicates_caps_recent_history_and_formats_resolver_badges() {
    let mut ap = AutoplayState::default();
    assert!(ap.enabled);
    assert!(ap.wants_refill(2, false, false));
    assert!(!ap.wants_refill(3, false, false));
    assert!(!ap.wants_refill(0, true, false), "manual station wins");
    assert!(
        !ap.wants_refill(0, false, true),
        "repeat mode pauses autoplay"
    );

    for idx in 0..(AUTOPLAY_RECENT_CAP + 8) {
        ap.record_played(&format!("tr-{idx}"));
    }
    assert_eq!(ap.recent_track_ids.len(), AUTOPLAY_RECENT_CAP);
    assert_eq!(
        ap.recent_track_ids.front().map(String::as_str),
        Some("tr-57")
    );
    ap.record_played("tr-50");
    assert_eq!(
        ap.recent_track_ids.front().map(String::as_str),
        Some("tr-50")
    );
    assert_eq!(ap.recent_track_ids.len(), AUTOPLAY_RECENT_CAP);

    let existing = vec![TrackId::new("yandex~t.1").expect("tid")];
    let fresh = ap.absorb(
        "auto-7".to_owned(),
        "yandex".to_owned(),
        vec![
            auto_track("yandex~t.1", "yandex", None),
            auto_track("yandex~t.2", "yandex", Some("library")),
            auto_track("yandex~t.3", "yandex", Some("tidal")),
            auto_track("tr-local-9", "library", Some("library")),
            auto_track("yandex~t.2", "yandex", Some("library")),
        ],
        &existing,
    );
    assert_eq!(
        fresh.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["yandex~t.2", "yandex~t.3", "tr-local-9"]
    );
    assert_eq!(
        ap.queue_badge_for(&TrackId::new("yandex~t.2").expect("tid"), str::to_owned),
        Some("from Library".to_owned())
    );
    assert_eq!(
        ap.queue_badge_for(&TrackId::new("yandex~t.3").expect("tid"), |_| {
            "TIDAL".to_owned()
        }),
        Some("via TIDAL".to_owned())
    );
    assert_eq!(
        ap.queue_badge_for(&TrackId::new("tr-local-9").expect("tid"), str::to_owned),
        Some("Radio".to_owned())
    );

    ap.reset_session();
    assert!(ap.enabled, "session reset preserves enabled preference");
    assert!(ap.session_id.is_none());
    assert_eq!(ap.recent_track_ids.len(), AUTOPLAY_RECENT_CAP);
}
