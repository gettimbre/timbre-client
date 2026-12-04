//! Headless behavioral tests for `SyncCoordinator`.

mod sync_fakes;

use sync_fakes::{FakeBackend, FakeCache, playlist_summary, track};
use timbre_client_core::{SyncConfig, SyncCoordinator};
use timbre_client_kernel::{
    ActivitySyncPage, CacheStore, CatalogEntityKind, CatalogSyncPage, CatalogTombstone, NoopLogger,
    PlayQueue, Playlist, PlaylistId, PlaylistSyncPage, ServerId, SyncCursor, SyncResponse, Track,
    TrackId,
};

fn catalog_page(
    latest_seq: u64,
    next_cursor: SyncCursor,
    has_more: bool,
    reset_required: bool,
    tracks: Vec<Track>,
    tombstones: Vec<CatalogTombstone>,
) -> CatalogSyncPage {
    CatalogSyncPage {
        latest_seq,
        next_cursor,
        has_more,
        reset_required,
        artists: Vec::new(),
        albums: Vec::new(),
        tracks,
        tombstones,
    }
}

fn empty_catalog(seq: u64) -> CatalogSyncPage {
    catalog_page(
        seq,
        SyncCursor::Delta(seq),
        false,
        false,
        Vec::new(),
        Vec::new(),
    )
}

fn empty_playlists(seq: u64) -> PlaylistSyncPage {
    PlaylistSyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        playlists: Vec::new(),
        tombstones: Vec::new(),
    }
}

fn empty_activity(seq: u64, play_queue: Option<PlayQueue>) -> ActivitySyncPage {
    ActivitySyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        stars: Vec::new(),
        ratings: Vec::new(),
        track_plays: Vec::new(),
        bookmarks: Vec::new(),
        play_queue,
        tombstones: Vec::new(),
    }
}

#[test]
fn multi_page_bootstrap_and_playlist_hydration() {
    let srv = ServerId::new("home-srv").unwrap();
    let tr1 = TrackId::new("tr-1").unwrap();
    let tr2 = TrackId::new("tr-2").unwrap();
    let pl1 = PlaylistId::new("pl-1").unwrap();
    let pl_v1 = playlist_summary("pl-1", "Night Drive", 10_000);

    let cache = FakeCache::default();
    let backend = FakeBackend::default();
    backend.set_playlist(Playlist {
        summary: pl_v1.clone(),
        track_ids: vec![tr1.clone(), tr2.clone()],
    });

    backend.push_sync(SyncResponse {
        catalog: Some(catalog_page(
            2,
            SyncCursor::Bootstrap {
                after_seq: 1,
                snapshot_seq: 2,
            },
            true,
            false,
            vec![track("tr-1", "Dawn", Some("val-v1"))],
            Vec::new(),
        )),
        playlists: Some(PlaylistSyncPage {
            playlists: vec![pl_v1.clone()],
            ..empty_playlists(1)
        }),
        activity: Some(empty_activity(1, None)),
    });
    backend.push_sync(SyncResponse {
        catalog: Some(catalog_page(
            2,
            SyncCursor::Delta(2),
            false,
            false,
            vec![track("tr-2", "Dusk", Some("val-v1"))],
            Vec::new(),
        )),
        playlists: None,
        activity: None,
    });

    let coordinator = SyncCoordinator::new(SyncConfig {
        page_limit: 1,
        ..SyncConfig::default()
    });
    let report = coordinator
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("bootstrap succeeds");
    assert_eq!(report.catalog_pages, 2);
    assert_eq!(report.playlists_hydrated, 1);
    assert_eq!(report.catalog_cursor, SyncCursor::Delta(2));
    assert_eq!(
        cache.playlist(&srv, &pl1).unwrap().unwrap().track_ids,
        vec![tr1, tr2]
    );

    // Repeating same playlist updated_at_ms must NOT re-hydrate.
    backend.push_sync(SyncResponse {
        catalog: Some(empty_catalog(2)),
        playlists: Some(PlaylistSyncPage {
            playlists: vec![pl_v1],
            ..empty_playlists(2)
        }),
        activity: Some(empty_activity(1, None)),
    });
    let second = coordinator
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("noop delta succeeds");
    assert_eq!(second.playlists_hydrated, 0);
}

#[test]
fn delta_tombstones_prune_playlists_queue_and_flag_changed_validators() {
    let srv = ServerId::new("home-srv").unwrap();
    let tr1 = TrackId::new("tr-1").unwrap();
    let tr2 = TrackId::new("tr-2").unwrap();
    let pl1 = PlaylistId::new("pl-1").unwrap();

    let cache = FakeCache::default();
    cache.seed_offline(&srv, tr1.clone(), Some("val-v1"));
    cache.seed_offline(&srv, tr2.clone(), Some("val-keep"));
    cache
        .save_hydrated_playlist(
            &srv,
            &Playlist {
                summary: playlist_summary("pl-1", "Mix", 10_000),
                track_ids: vec![tr1.clone(), tr2.clone()],
            },
        )
        .unwrap();
    cache
        .apply_activity_sync(
            &srv,
            &empty_activity(
                1,
                Some(PlayQueue {
                    track_ids: vec![tr1.clone(), tr2.clone()],
                    current_index: Some(1),
                    position_ms: 42_000,
                    changed_by: "desk".to_owned(),
                    changed_at_ms: 5_000,
                }),
            ),
        )
        .unwrap();

    let backend = FakeBackend::default();
    backend.push_sync(SyncResponse {
        catalog: Some(catalog_page(
            4,
            SyncCursor::Delta(4),
            false,
            false,
            vec![track("tr-1", "Dawn (FLAC Upgrade)", Some("val-v2-flac"))],
            vec![CatalogTombstone {
                seq: 4,
                kind: CatalogEntityKind::Track,
                id: "tr-2".to_owned(),
            }],
        )),
        playlists: Some(empty_playlists(1)),
        activity: Some(empty_activity(1, None)),
    });

    let report = SyncCoordinator::default()
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("delta succeeds");
    assert_eq!(report.tracks_pruned, 1);
    assert_eq!(report.offline_marked_stale, 1);
    assert!(cache.offline_bundle(&srv, &tr1).unwrap().unwrap().stale);
    assert!(cache.offline_bundle(&srv, &tr2).unwrap().unwrap().stale);
    assert_eq!(
        cache.playlist(&srv, &pl1).unwrap().unwrap().track_ids,
        vec![tr1.clone()]
    );
    assert_eq!(
        cache.play_queue(&srv).unwrap().unwrap().track_ids,
        vec![tr1]
    );
}

#[test]
fn reset_required_wipes_only_affected_server_and_domain() {
    let srv_a = ServerId::new("srv-a").unwrap();
    let srv_b = ServerId::new("srv-b").unwrap();
    let cache = FakeCache::default();

    cache
        .apply_catalog_sync(
            &srv_b,
            &catalog_page(
                5,
                SyncCursor::Delta(5),
                false,
                false,
                vec![track("other-tr", "Untouched", None)],
                Vec::new(),
            ),
        )
        .unwrap();
    cache
        .apply_catalog_sync(
            &srv_a,
            &catalog_page(
                1,
                SyncCursor::Delta(1),
                false,
                false,
                vec![track("stale-tr", "Old", None)],
                Vec::new(),
            ),
        )
        .unwrap();
    cache
        .save_hydrated_playlist(
            &srv_a,
            &Playlist {
                summary: playlist_summary("pl-keep", "Keep Me", 9_000),
                track_ids: vec![TrackId::new("fresh-tr").unwrap()],
            },
        )
        .unwrap();

    let backend = FakeBackend::default();
    backend.push_sync(SyncResponse {
        catalog: Some(catalog_page(
            10,
            SyncCursor::START,
            false,
            true,
            Vec::new(),
            Vec::new(),
        )),
        playlists: Some(empty_playlists(1)),
        activity: Some(empty_activity(1, None)),
    });
    backend.push_sync(SyncResponse {
        catalog: Some(catalog_page(
            10,
            SyncCursor::Delta(10),
            false,
            false,
            vec![track("fresh-tr", "Fresh", None)],
            Vec::new(),
        )),
        playlists: None,
        activity: None,
    });

    let report = SyncCoordinator::default()
        .sync_all(&srv_a, &backend, &cache, &NoopLogger)
        .expect("single reset recovers cleanly");
    assert_eq!(report.domain_resets, 1);
    assert!(
        cache
            .track(&srv_a, &TrackId::new("stale-tr").unwrap())
            .unwrap()
            .is_none()
    );
    assert!(
        cache
            .track(&srv_a, &TrackId::new("fresh-tr").unwrap())
            .unwrap()
            .is_some()
    );
    assert!(
        cache
            .playlist(&srv_a, &PlaylistId::new("pl-keep").unwrap())
            .unwrap()
            .is_some()
    );
    assert!(
        cache
            .track(&srv_b, &TrackId::new("other-tr").unwrap())
            .unwrap()
            .is_some()
    );
}

#[test]
fn reset_loop_guard_aborts_misbehaving_server() {
    let srv = ServerId::new("srv-loop").unwrap();
    let cache = FakeCache::default();
    let backend = FakeBackend::default();
    for _ in 0..2 {
        backend.push_sync(SyncResponse {
            catalog: Some(catalog_page(
                11,
                SyncCursor::START,
                false,
                true,
                Vec::new(),
                Vec::new(),
            )),
            playlists: Some(empty_playlists(1)),
            activity: Some(empty_activity(1, None)),
        });
    }
    let coordinator = SyncCoordinator::new(SyncConfig {
        max_resets_per_domain: 1,
        ..SyncConfig::default()
    });
    let err = coordinator
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect_err("reset loop must abort");
    assert_eq!(
        err.code,
        timbre_client_core::sync::failures::SYNC_RESET_LOOP
    );
}

#[test]
fn retry_hydrates_unhydrated_playlists_after_mid_sync_503() {
    let srv = ServerId::new("srv-retry").unwrap();
    let tr1 = TrackId::new("tr-1").unwrap();
    let pl1 = PlaylistId::new("pl-retry").unwrap();
    let summary = playlist_summary("pl-retry", "Roadtrip", 20_000);

    let cache = FakeCache::default();
    let backend = FakeBackend::default();
    backend.set_playlist(Playlist {
        summary: summary.clone(),
        track_ids: vec![tr1.clone()],
    });
    backend.fail_next_playlist_with_503();

    // First sync advances playlists cursor to d:5, then fails 503 during playlist hydration.
    backend.push_sync(SyncResponse {
        catalog: Some(empty_catalog(1)),
        playlists: Some(PlaylistSyncPage {
            playlists: vec![summary],
            ..empty_playlists(5)
        }),
        activity: Some(empty_activity(1, None)),
    });
    let err = SyncCoordinator::default()
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect_err("transient 503 aborts first sync");
    assert_eq!(err.http_status, Some(503));
    assert_eq!(cache.unhydrated_playlists(&srv).unwrap(), vec![pl1.clone()]);

    // Retry receives EMPTY playlist delta because cursor already advanced to d:5,
    // yet SyncCoordinator still hydrates pl-retry from CacheStore::unhydrated_playlists.
    backend.push_sync(SyncResponse {
        catalog: Some(empty_catalog(1)),
        playlists: Some(empty_playlists(5)),
        activity: Some(empty_activity(1, None)),
    });
    let report = SyncCoordinator::default()
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("retry completes hydration");
    assert_eq!(report.playlists_hydrated, 1);
    assert_eq!(
        cache.unhydrated_playlists(&srv).unwrap(),
        Vec::<PlaylistId>::new()
    );
    assert_eq!(
        cache.playlist(&srv, &pl1).unwrap().unwrap().track_ids,
        vec![tr1]
    );
}
