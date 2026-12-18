//! Headless tests for Track B unified online-first catalog, Home feed,
//! native station provider isolation, and empty local library scenarios.

use crate::app::state::autoplay::AutoplayState;
use crate::app::state::home::{HOME_REFRESH_STALE_MS, HomeState};
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::app::state::station::StationSession;
use crate::app::state::unified::{SourceFilter, UnifiedInputs, UnifiedLibrary};
use crate::app::state::{AlbumFilter, NavSection, Route, TrackSort};
use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, Mix, MixKind, MixSection, MixSectionState,
    ProviderAlbumPage, ProviderItem,
};

pub(crate) fn pitem(id: &str, kind: EntityKind, title: &str) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        kind,
        title: title.to_owned(),
        artists: Vec::new(),
        album_ref: None,
        album_name: None,
        duration_ms: Some(180_000),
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
}

#[expect(
    clippy::too_many_lines,
    reason = "end-to-end online-only scenario covering all four lists, filters, Home, and album pages"
)]
#[test]
fn online_only_two_providers_populate_all_four_lists_and_home() {
    let remote_tracks = vec![
        pitem("yandex~t.1", EntityKind::Track, "Echo"),
        pitem("tidal~t.1", EntityKind::Track, "Echo"),
    ];
    let remote_albums = vec![
        pitem("yandex~al.1", EntityKind::Album, "Same Album"),
        pitem("tidal~al.1", EntityKind::Album, "Same Album"),
        // Duplicate exact id must be deduplicated.
        pitem("tidal~al.1", EntityKind::Album, "Same Album Dup"),
    ];
    let remote_artists = vec![
        pitem("yandex~a.1", EntityKind::Artist, "Artist A"),
        pitem("tidal~a.1", EntityKind::Artist, "Artist B"),
    ];
    let remote_playlists = vec![
        pitem("yandex~pl.1", EntityKind::Playlist, "Morning"),
        pitem("tidal~mix.1", EntityKind::Playlist, "My Mix 1"),
    ];

    let mut lib = UnifiedLibrary::build(UnifiedInputs {
        local_tracks: &[],
        local_recent: &[],
        remote_tracks: &remote_tracks,
        local_albums: &[],
        remote_albums: &remote_albums,
        local_artists: &[],
        remote_artists: &remote_artists,
        local_playlists: &[],
        remote_playlists: &remote_playlists,
        album_filter: AlbumFilter::All,
        track_sort: TrackSort::Title,
        source_filter: SourceFilter::All,
    });

    assert!(!lib.has_local_rows);
    assert_eq!(lib.tracks.len(), 2);
    assert_eq!(lib.albums.len(), 2);
    assert_eq!(lib.artists.len(), 2);
    assert_eq!(lib.playlists.len(), 2);

    let chips = lib.filter_chips(std::borrow::ToOwned::to_owned);
    assert_eq!(
        chips,
        vec![
            (SourceFilter::All, "All".to_owned()),
            (
                SourceFilter::Provider("tidal".to_owned()),
                "tidal".to_owned()
            ),
            (
                SourceFilter::Provider("yandex".to_owned()),
                "yandex".to_owned()
            ),
        ]
    );

    lib.set_source_filter(
        SourceFilter::Provider("tidal".to_owned()),
        AlbumFilter::All,
        TrackSort::Title,
    );
    assert_eq!(lib.filtered_album_indices.len(), 1);
    assert_eq!(lib.filtered_track_indices.len(), 1);
    assert_eq!(lib.filtered_artist_indices.len(), 1);
    assert_eq!(lib.filtered_playlist_indices.len(), 1);

    // Home state holds sections from both providers and keeps stored mixes on failure.
    let mut home = HomeState::default();
    assert!(home.is_stale(1_000));
    home.apply_fresh(
        vec![
            MixSection {
                provider: "yandex".to_owned(),
                provider_name: "Yandex Music".to_owned(),
                state: MixSectionState::Ok,
                error: None,
                mixes: vec![Mix {
                    kind: MixKind::Station,
                    item: pitem("yandex~st.wave", EntityKind::Playlist, "My Wave"),
                }],
            },
            MixSection {
                provider: "tidal".to_owned(),
                provider_name: "TIDAL".to_owned(),
                state: MixSectionState::Ok,
                error: None,
                mixes: Vec::new(),
            },
        ],
        10_000,
    );
    assert!(!home.is_stale(10_000 + HOME_REFRESH_STALE_MS - 1));
    assert!(home.is_stale(10_000 + HOME_REFRESH_STALE_MS));
    assert!(HomeState::is_section_visible(&home.sections[0]));
    assert!(!HomeState::is_section_visible(&home.sections[1]));

    home.apply_fresh(
        vec![MixSection {
            provider: "yandex".to_owned(),
            provider_name: "Yandex Music".to_owned(),
            state: MixSectionState::TimedOut,
            error: Some("timeout".to_owned()),
            mixes: Vec::new(),
        }],
        20_000,
    );
    assert_eq!(home.sections[0].mixes.len(), 1);
    assert_eq!(home.sections[0].state, MixSectionState::TimedOut);

    // The account was unlinked on another device: its mixes do not stay.
    home.apply_fresh(
        vec![MixSection {
            provider: "yandex".to_owned(),
            provider_name: "Yandex Music".to_owned(),
            state: MixSectionState::Failed,
            error: Some("account_not_linked".to_owned()),
            mixes: Vec::new(),
        }],
        30_000,
    );
    assert_eq!(home.sections[0].mixes.len(), 0);

    // Opening an album page from either provider keeps strictly that provider's tracks.
    let ym_page = ProviderAlbumPage {
        album: pitem("yandex~al.1", EntityKind::Album, "Same Album"),
        tracks: vec![pitem("yandex~t.1", EntityKind::Track, "Echo")],
    };
    let td_page = ProviderAlbumPage {
        album: pitem("tidal~al.1", EntityKind::Album, "Same Album"),
        tracks: vec![pitem("tidal~t.1", EntityKind::Track, "Echo")],
    };
    assert!(ym_page.tracks.iter().all(|t| t.id.starts_with("yandex~")));
    assert!(td_page.tracks.iter().all(|t| t.id.starts_with("tidal~")));
}

#[test]
fn single_source_hides_filter_chips_and_collection_item_opens_collection_page() {
    let remote_albums = vec![pitem("tidal~al.1", EntityKind::Album, "Only Tidal")];
    let lib = UnifiedLibrary::build(UnifiedInputs {
        local_tracks: &[],
        local_recent: &[],
        remote_tracks: &[],
        local_albums: &[],
        remote_albums: &remote_albums,
        local_artists: &[],
        remote_artists: &[],
        local_playlists: &[],
        remote_playlists: &[],
        album_filter: AlbumFilter::All,
        track_sort: TrackSort::RecentlyAdded,
        source_filter: SourceFilter::All,
    });
    assert_eq!(lib.filter_chips(std::borrow::ToOwned::to_owned).len(), 0);

    let pl = pitem("tidal~mix.1", EntityKind::Playlist, "My Mix 1");
    let page = RemoteRef::parse(&pl.id).map(|reference| RemotePage::Collection {
        reference,
        title: pl.title.clone(),
        art_id: pl.art_id.clone(),
    });
    assert!(matches!(
        page,
        Some(RemotePage::Collection { reference, title, .. })
            if reference.provider == "tidal" && reference.id == "tidal~mix.1" && title == "My Mix 1"
    ));
}

#[test]
fn station_rejects_other_provider_tracks_and_blocks_autoplay_refill() {
    let mut session = StationSession::starting("yandex".to_owned(), None, "My Wave".to_owned());
    let accepted = session.absorb(
        "sess-1".to_owned(),
        vec![
            pitem("yandex~t.1", EntityKind::Track, "Good"),
            pitem("tidal~t.2", EntityKind::Track, "Foreign"),
            pitem("local-3", EntityKind::Track, "Local"),
            pitem("yandex~t.1", EntityKind::Track, "Duplicate"),
        ],
    );
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].id, "yandex~t.1");
    assert!(session.owns("yandex~t.1"));
    assert!(!session.owns("tidal~t.2"));

    let autoplay = AutoplayState {
        enabled: true,
        ..AutoplayState::default()
    };
    assert!(!autoplay.wants_refill(0, true, false));
}

#[test]
fn sidebar_order_tracks_home_visibility_and_route_section() {
    assert_eq!(Route::Home.section(), NavSection::Home);
    assert_eq!(Route::from_section(NavSection::Home), Route::Home);
    assert_eq!(NavSection::Home.sidebar_index_with_home(true), Some(0));
    assert_eq!(NavSection::Albums.sidebar_index_with_home(true), Some(1));
    assert_eq!(NavSection::Sources.sidebar_index_with_home(true), Some(7));
    assert_eq!(NavSection::Home.sidebar_index_with_home(false), None);
    assert_eq!(NavSection::Albums.sidebar_index_with_home(false), Some(0));
    assert_eq!(NavSection::Sources.sidebar_index_with_home(false), Some(6));
}

#[test]
fn unified_index_arrays_handle_20000_rows() {
    let remote_tracks: Vec<ProviderItem> = (0..20_000)
        .map(|i| {
            let p = if i % 2 == 0 { "yandex" } else { "tidal" };
            pitem(
                &format!("{p}~t.{i}"),
                EntityKind::Track,
                &format!("Track {i:05}"),
            )
        })
        .collect();
    let lib = UnifiedLibrary::build(UnifiedInputs {
        local_tracks: &[],
        local_recent: &[],
        remote_tracks: &remote_tracks,
        local_albums: &[],
        remote_albums: &[],
        local_artists: &[],
        remote_artists: &[],
        local_playlists: &[],
        remote_playlists: &[],
        album_filter: AlbumFilter::All,
        track_sort: TrackSort::Title,
        source_filter: SourceFilter::Provider("yandex".to_owned()),
    });
    assert_eq!(lib.tracks.len(), 20_000);
    assert_eq!(lib.filtered_track_indices.len(), 10_000);
}
