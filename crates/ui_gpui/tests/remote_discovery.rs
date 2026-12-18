//! Behavioral tests for remote discovery: capability-gated album and artist
//! links, disc grouping and release badges, the station session and its
//! feedback pulse, and optimistic provider writes.

use std::time::{Duration, Instant};
use timbre_client_kernel::{
    AlbumId, ArtistId, Delivery, EntityKind, EntityMetadata, ProviderAuthKind, ProviderHealth,
    ProviderItem, ProviderStatus, StationEvent,
};
use timbre_ui_gpui::app::state::SourcesUiState;
use timbre_ui_gpui::app::state::format_meta::{format_release_date, release_type_badge};
use timbre_ui_gpui::app::state::remote::{
    EntityLink, FeedbackPulse, LikeLedger, RemotePage, RemoteRef, StationSession, disc_groups,
    split_discography,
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
        setup: timbre_client_kernel::ProviderSetup::default(),
    }
}

fn item(id: &str, kind: EntityKind) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        kind,
        title: format!("Title {id}"),
        artists: Vec::new(),
        album_ref: None,
        album_name: None,
        duration_ms: Some(214_000),
        isrc: None,
        art_id: None,
        explicit: None,
        track_number: None,
        disc_number: None,
        year: None,
        delivery: Delivery::Timed,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
    }
}

fn on_disc(id: &str, disc: u32) -> ProviderItem {
    ProviderItem {
        disc_number: Some(disc),
        ..item(id, EntityKind::Track)
    }
}

fn release(id: &str, album_type: &str) -> ProviderItem {
    let mut r = item(id, EntityKind::Album);
    r.meta.album_type = Some(album_type.to_owned());
    r
}

#[test]
fn album_and_artist_links_follow_the_provider_capabilities() {
    let mut sources = SourcesUiState {
        providers: vec![provider("sc", &["search", "album"])],
        ..SourcesUiState::default()
    };

    assert_eq!(sources.album_link(&AlbumId::unknown()), None);
    let local = AlbumId::new("al-1").expect("local album id");
    assert_eq!(
        sources.album_link(&local),
        Some(EntityLink::LocalAlbum(local))
    );
    let remote = AlbumId::new("sc~a.9").expect("remote album id");
    assert_eq!(
        sources.album_link(&remote),
        Some(EntityLink::Remote(RemotePage::Album(RemoteRef {
            provider: "sc".to_owned(),
            id: "sc~a.9".to_owned(),
        })))
    );

    // No `artist` capability: the credit stays plain text.
    let artist = ArtistId::new("sc~u.4").expect("remote artist id");
    assert_eq!(sources.artist_link(&artist), None);
    // A provider that is gone serves no album page either.
    let gone = AlbumId::new("ym~a.1").expect("remote album id");
    assert_eq!(sources.album_link(&gone), None);

    sources.providers = vec![provider("sc", &["album", "artist"])];
    assert!(matches!(
        sources.artist_link(&artist),
        Some(EntityLink::Remote(RemotePage::Artist(_)))
    ));
    assert!(matches!(
        sources.item_page(&item("sc~a.9", EntityKind::Album)),
        Some(RemotePage::Album(_))
    ));
    assert_eq!(
        sources.item_page(&item("sc~t.1", EntityKind::Track)),
        None,
        "a track search result plays instead of opening a page"
    );
}

#[test]
fn album_tracklist_groups_by_disc_and_badges_the_release_type() {
    let single_disc = vec![on_disc("sc~t.1", 1), on_disc("sc~t.2", 1)];
    assert_eq!(disc_groups(&single_disc), vec![(None, vec![0, 1])]);

    let double = vec![
        on_disc("sc~t.1", 1),
        on_disc("sc~t.2", 2),
        on_disc("sc~t.3", 1),
        on_disc("sc~t.4", 2),
    ];
    assert_eq!(
        disc_groups(&double),
        vec![(Some(1), vec![0, 2]), (Some(2), vec![1, 3])]
    );

    assert_eq!(release_type_badge(Some("album")), Some("LP"));
    assert_eq!(release_type_badge(Some("EP")), Some("EP"));
    assert_eq!(release_type_badge(Some("single")), Some("Single"));
    assert_eq!(release_type_badge(Some("mixtape")), None);
    assert_eq!(format_release_date("2021-06-04"), "4 June 2021");
    assert_eq!(format_release_date("2021-06"), "June 2021");
    assert_eq!(format_release_date("2021"), "2021");
}

#[test]
fn discography_splits_singles_and_eps_from_albums() {
    let releases = vec![
        release("sc~a.1", "album"),
        release("sc~a.2", "single"),
        release("sc~a.3", "ep"),
        item("sc~a.4", EntityKind::Album),
    ];
    let (albums, singles) = split_discography(&releases);
    let ids = |v: Vec<&ProviderItem>| v.into_iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(albums), vec!["sc~a.1", "sc~a.4"]);
    assert_eq!(ids(singles), vec!["sc~a.2", "sc~a.3"]);
}

#[test]
fn station_feeds_only_new_tracks_and_refills_when_the_queue_runs_low() {
    let mut station = StationSession::starting(
        "ym".to_owned(),
        Some(("ym~t.1".to_owned(), EntityKind::Track)),
        "Wave from Song".to_owned(),
    );
    assert!(!station.wants_more(0), "no refill before the first batch");

    let first = station.absorb(
        "s-1".to_owned(),
        vec![
            item("ym~t.2", EntityKind::Track),
            item("ym~t.3", EntityKind::Track),
            item("ym~a.1", EntityKind::Album),
        ],
    );
    assert_eq!(
        first.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        vec!["ym~t.2", "ym~t.3"]
    );
    assert_eq!(station.session.as_deref(), Some("s-1"));
    assert!(station.owns("ym~t.3"));
    assert!(!station.wants_more(2));
    assert!(station.wants_more(1));

    station.fetching = true;
    assert!(!station.wants_more(0), "one refill at a time");
    let second = station.absorb(
        "s-1".to_owned(),
        vec![
            item("ym~t.3", EntityKind::Track),
            item("ym~t.4", EntityKind::Track),
        ],
    );
    assert_eq!(
        second.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        vec!["ym~t.4"],
        "a repeated track is not queued twice"
    );

    station.last_feedback = Some(("ym~t.4".to_owned(), StationEvent::Like));
    assert_eq!(station.feedback_for("ym~t.4"), Some(StationEvent::Like));
    assert_eq!(station.feedback_for("ym~t.2"), None);
}

#[test]
fn station_stops_when_its_provider_drops_the_capability() {
    let mut sources = SourcesUiState {
        providers: vec![provider("ym", &["search", "station"])],
        ..SourcesUiState::default()
    };
    sources.remote.station = Some(StationSession::starting(
        "ym".to_owned(),
        None,
        "My wave".to_owned(),
    ));
    sources.reconcile_with_providers();
    assert!(sources.remote.station.is_some());

    sources.providers = vec![provider("ym", &["search"])];
    sources.reconcile_with_providers();
    assert_eq!(sources.remote.station, None);
}

#[test]
fn feedback_pulse_regrows_from_a_quarter_and_settles() {
    let mut pulse = FeedbackPulse::default();
    let t0 = Instant::now();
    assert_eq!(pulse.sample(t0), None);

    pulse.trigger(StationEvent::Like, false);
    assert_eq!(
        pulse.sample(t0),
        Some((StationEvent::Like, FeedbackPulse::FROM_SCALE))
    );
    let (event, mid) = pulse
        .sample(t0 + Duration::from_millis(60))
        .expect("pulse in flight");
    assert_eq!(event, StationEvent::Like);
    assert!(
        mid > FeedbackPulse::FROM_SCALE && mid < 1.0,
        "scale {mid} should be between the start and full size"
    );
    assert_eq!(pulse.sample(t0 + Duration::from_secs(3)), None);

    pulse.trigger(StationEvent::Dislike, true);
    assert_eq!(pulse.sample(t0), None, "reduced motion shows no pulse");
}

#[test]
fn provider_like_is_optimistic_and_rolls_back_on_failure() {
    let mut likes = LikeLedger::default();
    assert!(likes.is_liked("ym~t.1", Some(true)));

    assert_eq!(likes.begin("ym~t.1", Some(false)), Some(true));
    assert!(likes.is_liked("ym~t.1", Some(false)), "shown liked at once");
    assert!(likes.is_pending("ym~t.1"));
    assert_eq!(
        likes.begin("ym~t.1", Some(false)),
        None,
        "a second press waits for the first write"
    );

    likes.rollback("ym~t.1", true);
    assert!(!likes.is_liked("ym~t.1", Some(false)));
    assert!(!likes.is_pending("ym~t.1"));

    assert_eq!(likes.begin("ym~t.1", Some(false)), Some(true));
    likes.commit("ym~t.1");
    assert!(likes.is_liked("ym~t.1", Some(false)));
    assert!(!likes.is_pending("ym~t.1"));
}

#[test]
fn removed_playlist_track_returns_to_its_place_when_the_write_fails() {
    let mut sources = SourcesUiState {
        selected_provider: Some("ym".to_owned()),
        selected_collection: Some(("p.7".to_owned(), "Road".to_owned())),
        collection_items: vec![
            item("ym~t.1", EntityKind::Track),
            item("ym~t.2", EntityKind::Track),
            item("ym~t.3", EntityKind::Track),
        ],
        ..SourcesUiState::default()
    };
    assert_eq!(sources.open_collection_wire_id().as_deref(), Some("ym~p.7"));

    let (pos, removed) = sources
        .take_collection_item("ym~t.2")
        .expect("track is in the playlist");
    assert_eq!(pos, 1);
    assert_eq!(sources.collection_items.len(), 2);
    sources.restore_collection_item(pos, removed);
    assert_eq!(
        sources
            .collection_items
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ym~t.1", "ym~t.2", "ym~t.3"]
    );
}
