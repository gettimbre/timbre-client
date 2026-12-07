//! Behavioral tests for precomputed catalog sort orders, filtered album
//! index arrays, memoized search filtering, route transitions, and O(1) lookup.

use std::sync::Arc;
use timbre_client_core::SearchIndex;
use timbre_client_kernel::{
    Album, AlbumId, ArtId, InvalidId, ReplayGain, SearchEntry, SphereMode, Track, TrackId,
};
use timbre_ui_gpui::app::search_results::{collect_search_matches, ensure_cached_search};
use timbre_ui_gpui::app::state::{
    AlbumFilter, AppViewState, Route, SearchFilter, TrackSort, build_track_index,
    build_track_sort_orders,
};

fn make_track(
    id: &str,
    title: &str,
    artist: &str,
    album_id: &str,
    created_at_ms: u64,
    genres: Vec<String>,
) -> Result<Track, InvalidId> {
    Ok(Track {
        id: TrackId::new(id)?,
        title: title.to_owned(),
        sort_name: None,
        album_id: AlbumId::new(album_id)?,
        album: "Album".to_owned(),
        display_artist: artist.to_owned(),
        display_album_artist: artist.to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
        genres,
        musicbrainz_id: None,
        isrc: Vec::new(),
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
        cover_art_id: None,
        duration_ms: 215_000,
        size: 12_000_000,
        bitrate_kbps: None,
        sample_rate: Some(44_100),
        channels: Some(2),
        bit_depth: Some(16),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: None,
        created_at_ms,
    })
}

fn make_album(
    id: &str,
    name: &str,
    artist: &str,
    created_at_ms: u64,
    art: Option<&str>,
    genres: Vec<String>,
) -> Result<Album, InvalidId> {
    Ok(Album {
        id: AlbumId::new(id)?,
        name: name.to_owned(),
        sort_name: None,
        order_name: name.to_ascii_lowercase(),
        display_artist: artist.to_owned(),
        credits: Vec::new(),
        musicbrainz_id: None,
        release_group_id: None,
        version: None,
        release_types: Vec::new(),
        compilation: None,
        year: Some(2024),
        original_release_date: None,
        release_date: None,
        disc_titles: Vec::new(),
        record_labels: Vec::new(),
        moods: Vec::new(),
        genres,
        explicit_status: None,
        cover_art_id: art.map(ArtId::new).transpose()?,
        song_count: 1,
        duration_ms: 215_000,
        created_at_ms,
    })
}

#[test]
fn catalog_track_sort_orders_and_filtered_album_indices_match_contracts() -> Result<(), InvalidId> {
    let albums = vec![
        make_album("alb-old", "Older", "Artist", 100, Some("art-1"), Vec::new())?,
        make_album("alb-new", "Newer", "Artist", 500, None, Vec::new())?,
    ];
    let t1 = make_track("t1", "Zebra", "Alpha", "alb-new", 500, Vec::new())?;
    let t2 = make_track("t2", "Apple", "Zeta", "alb-old", 100, Vec::new())?;

    let mut state = AppViewState::default();
    state.catalog.set_albums(albums.clone());
    let tracks = vec![t2.clone(), t1.clone()];
    state.catalog.track_orders = build_track_sort_orders(&tracks, &albums);
    state.catalog.track_index = build_track_index(&tracks);
    state.catalog.tracks = Arc::from(tracks);

    state.catalog.track_sort = TrackSort::RecentlyAdded;
    assert_eq!(
        state.catalog.sorted_track_at(0).map(|t| t.id.as_str()),
        Some("t1")
    );
    assert_eq!(
        state.catalog.sorted_track_at(1).map(|t| t.id.as_str()),
        Some("t2")
    );

    state.catalog.track_sort = TrackSort::Title;
    assert_eq!(
        state.catalog.sorted_track_at(0).map(|t| t.id.as_str()),
        Some("t2")
    );
    assert_eq!(
        state.catalog.sorted_track_at(1).map(|t| t.id.as_str()),
        Some("t1")
    );

    state.catalog.track_sort = TrackSort::Artist;
    assert_eq!(
        state.catalog.sorted_track_at(0).map(|t| t.id.as_str()),
        Some("t1")
    );
    assert_eq!(
        state.catalog.sorted_track_at(1).map(|t| t.id.as_str()),
        Some("t2")
    );

    assert_eq!(
        state.catalog.track_by_id(&t1.id).map(|t| t.title.as_str()),
        Some("Zebra")
    );

    assert_eq!(state.catalog.filtered_album_indices.len(), 2);
    state.catalog.set_album_filter(AlbumFilter::Artwork);
    assert_eq!(state.catalog.filtered_album_indices.len(), 1);
    assert_eq!(
        state.catalog.filtered_album_at(0).map(|a| a.id.as_str()),
        Some("alb-old")
    );
    state.catalog.set_album_filter(AlbumFilter::Coverless);
    assert_eq!(state.catalog.filtered_album_indices.len(), 1);
    assert_eq!(
        state.catalog.filtered_album_at(0).map(|a| a.id.as_str()),
        Some("alb-new")
    );
    Ok(())
}

#[test]
fn route_transitions_clear_overlays_start_motion_and_leave_searching_sphere_mode()
-> Result<(), InvalidId> {
    let t0 = std::time::Instant::now();
    let mut state = AppViewState {
        expand_open: true,
        settings_open: true,
        search_query: "kino".to_owned(),
        ..AppViewState::default()
    };
    assert!(state.apply_route(Route::Search, t0));
    assert!(!state.expand_open);
    assert!(!state.settings_open);
    assert!(state.motion.stage_frame(t0).is_some());
    assert_eq!(state.active_sphere_mode(false), SphereMode::Searching);

    let t1 = t0 + std::time::Duration::from_millis(500);
    assert!(!state.apply_route(Route::Search, t1));
    assert!(state.motion.stage_frame(t1).is_none());

    let aid = AlbumId::new("alb-1")?;
    assert!(state.apply_route(
        Route::Albums {
            detail: Some(aid.clone()),
        },
        t1,
    ));
    assert!(state.motion.stage_frame(t1).is_some());
    assert!(state.motion.back_chevron_frame(t1).is_some());
    assert!(state.route.is_album_detail());
    assert_eq!(state.route.detail_album(), Some(&aid));
    assert_eq!(state.active_sphere_mode(false), SphereMode::Exploring);
    Ok(())
}

#[test]
fn search_intersects_genre_with_query_and_respects_scope_filters() -> Result<(), InvalidId> {
    let mut state = AppViewState::default();
    state.catalog.set_albums(vec![
        make_album("a1", "Cafe Night", "Kino", 0, None, vec!["Rock".to_owned()])?,
        make_album(
            "a2",
            "Cafe Morning",
            "Miles",
            0,
            None,
            vec!["Jazz".to_owned()],
        )?,
    ]);
    let tracks = vec![
        make_track("t1", "Cafe Song", "Kino", "a1", 0, vec!["Rock".to_owned()])?,
        make_track(
            "t2",
            "Cafe Blues",
            "Miles",
            "a2",
            0,
            vec!["Jazz".to_owned()],
        )?,
    ];
    let entries: Vec<SearchEntry> = tracks
        .iter()
        .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
        .collect();
    state.catalog.track_index = build_track_index(&tracks);
    state.catalog.tracks = Arc::from(tracks);
    state.catalog.search_index = Arc::new(SearchIndex::new(entries));

    state.search_filter = SearchFilter::Genre("Jazz".to_owned());
    ensure_cached_search(&mut state, "cafe");
    let cached = state.catalog.cached_search.as_ref().expect("cached");
    assert_eq!(cached.hits.len(), 1);
    assert_eq!(cached.hits[0].id.as_str(), "t2");
    assert_eq!(cached.albums.len(), 1);
    assert_eq!(cached.albums[0].id.as_str(), "a2");

    state.search_filter = SearchFilter::Tracks;
    let (hits, albums) = collect_search_matches(&state, "cafe");
    assert_eq!(hits.len(), 2);
    assert_eq!(albums.len(), 0);

    state.search_filter = SearchFilter::Albums;
    let (hits, albums) = collect_search_matches(&state, "cafe");
    assert_eq!(hits.len(), 0);
    assert_eq!(albums.len(), 2);

    // Genre search must still find matches even when >30 tracks in other genres match first.
    let mut big_tracks = Vec::with_capacity(45);
    for i in 0..40 {
        big_tracks.push(make_track(
            &format!("rock-{i}"),
            &format!("Night Track {i}"),
            "Rock Artist",
            "a1",
            0,
            vec!["Rock".to_owned()],
        )?);
    }
    big_tracks.push(make_track(
        "jazz-late",
        "Night Mood",
        "Miles",
        "a2",
        0,
        vec!["Jazz".to_owned()],
    )?);
    let big_entries: Vec<SearchEntry> = big_tracks
        .iter()
        .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
        .collect();
    state.catalog.track_index = build_track_index(&big_tracks);
    state.catalog.tracks = Arc::from(big_tracks);
    state.catalog.search_index = Arc::new(SearchIndex::new(big_entries));
    state.search_filter = SearchFilter::Genre("Jazz".to_owned());
    let (genre_hits, _) = collect_search_matches(&state, "night");
    assert_eq!(genre_hits.len(), 1);
    assert_eq!(genre_hits[0].id.as_str(), "jazz-late");
    Ok(())
}

#[test]
fn search_cache_invalidates_when_library_epoch_bumps() -> Result<(), InvalidId> {
    let mut state = AppViewState::default();
    state
        .catalog
        .set_albums(vec![make_album("a1", "Alpha", "One", 0, None, Vec::new())?]);
    ensure_cached_search(&mut state, "alpha");
    let first = state.catalog.cached_search.as_ref().expect("cached");
    assert_eq!(first.albums.len(), 1);
    assert_eq!(first.albums[0].id.as_str(), "a1");
    let epoch_before = state.catalog.library_epoch;

    state.catalog.set_albums(vec![make_album(
        "a2",
        "Alpha Two",
        "Two",
        0,
        None,
        Vec::new(),
    )?]);
    assert_eq!(state.catalog.library_epoch, epoch_before + 1);
    assert!(state.catalog.cached_search.is_none());

    ensure_cached_search(&mut state, "alpha");
    let refreshed = state.catalog.cached_search.as_ref().expect("refreshed");
    assert_eq!(refreshed.library_epoch, epoch_before + 1);
    assert_eq!(refreshed.albums.len(), 1);
    assert_eq!(refreshed.albums[0].id.as_str(), "a2");

    state.catalog.bump_epoch();
    assert_eq!(state.catalog.library_epoch, epoch_before + 2);
    assert!(state.catalog.cached_search.is_none());
    Ok(())
}
