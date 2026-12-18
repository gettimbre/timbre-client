//! Behavioral tests for the typed provider library in Sources: tab switching
//! across all four collection kinds, offset "Load more" paging, stale pages,
//! where library items lead, and the plain path for untyped providers.

use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, Page, PageQuery, ProviderAuthKind,
    ProviderCollectionKind, ProviderHealth, ProviderItem, ProviderStatus,
};
use timbre_ui_gpui::app::state::SourcesUiState;
use timbre_ui_gpui::app::state::remote::{RemotePage, RemoteRef};
use timbre_ui_gpui::app::state::sources_library::{
    LIBRARY_PAGE, LIBRARY_TAB_SLIDE_PX, LibraryOpen, LibraryTab,
};

fn provider(id: &str, capabilities: &[&str]) -> ProviderStatus {
    ProviderStatus {
        id: id.to_owned(),
        display_name: "Fixture Source".to_owned(),
        version: "0.3.0".to_owned(),
        auth_kind: ProviderAuthKind::OAuthPkce,
        deliveries: vec![Delivery::Bytes],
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
        duration_ms: None,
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

fn page(ids: &[&str], kind: EntityKind, offset: usize, has_more: bool) -> Page<ProviderItem> {
    Page {
        items: ids.iter().map(|id| item(id, kind)).collect(),
        offset,
        limit: LIBRARY_PAGE,
        has_more,
        next_cursor: None,
    }
}

fn browsing(capabilities: &[&str]) -> SourcesUiState {
    SourcesUiState {
        providers: vec![provider("ym", capabilities)],
        selected_provider: Some("ym".to_owned()),
        ..SourcesUiState::default()
    }
}

const TYPED: &[&str] = &["typed_collections", "album", "artist"];

#[test]
fn switching_tabs_walks_all_four_kinds_with_directional_slides() {
    let mut sources = browsing(TYPED);
    assert_eq!(
        sources.active_collection_kind(),
        Some(ProviderCollectionKind::Playlists)
    );
    assert_eq!(sources.switch_library_tab(LibraryTab::Playlists), None);

    let expected = [
        (LibraryTab::LikedTracks, ProviderCollectionKind::LikedTracks),
        (LibraryTab::SavedAlbums, ProviderCollectionKind::SavedAlbums),
        (
            LibraryTab::FollowedArtists,
            ProviderCollectionKind::FollowedArtists,
        ),
    ];
    for (tab, kind) in expected {
        sources.collections = vec![item("ym~stale", EntityKind::Playlist)];
        assert_eq!(sources.switch_library_tab(tab), Some(LIBRARY_TAB_SLIDE_PX));
        assert_eq!(sources.active_collection_kind(), Some(kind));
        assert_eq!(sources.collections, Vec::<ProviderItem>::new());
    }
    assert_eq!(
        sources.switch_library_tab(LibraryTab::Playlists),
        Some(-LIBRARY_TAB_SLIDE_PX)
    );
    assert_eq!(
        LibraryTab::ALL.map(LibraryTab::label),
        [
            "Playlists",
            "Liked Tracks",
            "Saved Albums",
            "Followed Artists"
        ]
    );
}

#[test]
fn reselecting_the_tab_closes_an_open_playlist() {
    let mut sources = browsing(TYPED);
    sources.selected_collection = Some(("1000:3".to_owned(), "Playlist of the Day".to_owned()));
    sources.collection_items = vec![item("ym~t.1", EntityKind::Track)];
    assert_eq!(
        sources.switch_library_tab(LibraryTab::Playlists),
        Some(LIBRARY_TAB_SLIDE_PX)
    );
    assert!(sources.selected_collection.is_none());
    assert_eq!(sources.collection_items, Vec::<ProviderItem>::new());
}

#[test]
fn load_more_pages_by_offset_and_skips_overlapping_ids() {
    let mut sources = browsing(TYPED);
    sources.switch_library_tab(LibraryTab::LikedTracks);
    assert!(sources.begin_load_more().is_none());

    let seq = sources.begin_collections_load(std::time::Instant::now());
    assert!(sources.begin_load_more().is_none());
    assert!(sources.apply_collections_page(
        seq,
        page(&["ym~t.1", "ym~t.2"], EntityKind::Track, 0, true),
        false,
    ));
    assert!(!sources.loading_collections);

    let (more_seq, query) = sources.begin_load_more().expect("second page");
    assert_eq!(
        query,
        PageQuery {
            offset: Some(2),
            limit: Some(LIBRARY_PAGE),
            cursor: None,
        }
    );
    assert!(sources.library_paging.loading_more);
    assert!(sources.begin_load_more().is_none());

    assert!(sources.apply_collections_page(
        more_seq,
        page(&["ym~t.2", "ym~t.3"], EntityKind::Track, 2, false),
        true,
    ));
    let ids: Vec<&str> = sources.collections.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["ym~t.1", "ym~t.2", "ym~t.3"]);
    assert_eq!(sources.library_paging.next_offset, 4);
    assert!(!sources.library_paging.has_more);
    assert!(sources.begin_load_more().is_none());
}

#[test]
fn a_page_for_a_previous_tab_is_dropped() {
    let mut sources = browsing(TYPED);
    let liked_seq = sources.begin_collections_load(std::time::Instant::now());
    sources.switch_library_tab(LibraryTab::SavedAlbums);
    let albums_seq = sources.begin_collections_load(std::time::Instant::now());

    assert!(!sources.apply_collections_page(
        liked_seq,
        page(&["ym~t.1"], EntityKind::Track, 0, false),
        false,
    ));
    assert_eq!(sources.collections, Vec::<ProviderItem>::new());
    assert!(sources.loading_collections);
    assert!(!sources.fail_collections_load(liked_seq));

    assert!(sources.apply_collections_page(
        albums_seq,
        page(&["ym~al.7"], EntityKind::Album, 0, false),
        false,
    ));
    assert_eq!(sources.collections.len(), 1);
}

#[test]
fn saved_albums_and_followed_artists_open_their_remote_pages() {
    let sources = browsing(TYPED);
    let album = item("ym~al.7", EntityKind::Album);
    let artist = item("ym~ar.9", EntityKind::Artist);
    assert_eq!(
        sources.library_open(&album),
        Some(LibraryOpen::Page(RemotePage::Album(RemoteRef {
            provider: "ym".to_owned(),
            id: "ym~al.7".to_owned(),
        })))
    );
    assert_eq!(
        sources.library_open(&artist),
        Some(LibraryOpen::Page(RemotePage::Artist(RemoteRef {
            provider: "ym".to_owned(),
            id: "ym~ar.9".to_owned(),
        })))
    );
}

#[test]
fn playlists_open_their_tracks_and_liked_tracks_play() {
    let sources = browsing(TYPED);
    assert_eq!(
        sources.library_open(&item("ym~1000:3", EntityKind::Playlist)),
        Some(LibraryOpen::Collection {
            collection_id: "1000:3".to_owned(),
            title: "Title ym~1000:3".to_owned(),
        })
    );
    assert_eq!(
        sources.library_open(&item("ym~t.1", EntityKind::Track)),
        Some(LibraryOpen::Play)
    );
}

#[test]
fn without_album_and_artist_pages_albums_fall_back_to_their_tracks() {
    let sources = browsing(&["typed_collections"]);
    assert_eq!(
        sources.library_open(&item("ym~al.7", EntityKind::Album)),
        Some(LibraryOpen::Collection {
            collection_id: "al.7".to_owned(),
            title: "Title ym~al.7".to_owned(),
        })
    );
    assert_eq!(
        sources.library_open(&item("ym~ar.9", EntityKind::Artist)),
        None
    );
}

#[test]
fn providers_without_typed_collections_keep_the_plain_list() {
    let mut sources = browsing(&["album", "artist"]);
    assert!(!sources.has_typed_library("ym"));
    assert_eq!(sources.active_collection_kind(), None);
    sources.library_tab = LibraryTab::SavedAlbums;
    assert_eq!(sources.active_collection_kind(), None);
}

#[test]
fn losing_the_provider_resets_the_library() {
    let mut sources = browsing(TYPED);
    sources.switch_library_tab(LibraryTab::FollowedArtists);
    sources.library_paging.has_more = true;
    sources.providers.clear();
    sources.reconcile_with_providers();
    assert_eq!(sources.selected_provider, None);
    assert_eq!(sources.library_tab, LibraryTab::Playlists);
    assert!(!sources.library_paging.has_more);
}
