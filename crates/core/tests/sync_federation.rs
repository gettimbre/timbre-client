//! Behavioral tests for federated `entities` sync ordering, mark-and-sweep
//! reset handling, and playlist/queue cache-miss `entities_batch` hydration.

mod sync_fakes;

use sync_fakes::{FakeBackend, FakeCache, playlist_summary};
use timbre_client_core::SyncCoordinator;
use timbre_client_kernel::{
    ActivitySyncPage, CacheStore, Capabilities, CatalogSyncPage, Delivery, EntityKind,
    EntitySourceLink, EntitySyncPage, FederatedEntity, NoopLogger, PlayQueue, Playlist, PlaylistId,
    PlaylistSyncPage, ServerId, SyncCursor, SyncDomain, SyncResponse, TrackId,
};

fn entity(id: &str, title: &str, seq: u64) -> FederatedEntity {
    let (source, native) = id.split_once('~').unwrap_or(("alpha", id));
    FederatedEntity {
        id: id.to_owned(),
        kind: EntityKind::Track,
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
        region: None,
        playable_formats: Vec::new(),
        provider_liked: None,
        rev: 1,
        seq,
        sources: vec![EntitySourceLink {
            source: source.to_owned(),
            native: native.to_owned(),
            delivery: Delivery::Bytes,
            origin: "origin".to_owned(),
            confidence: 100,
            quality_hint: None,
        }],
        unavailable: None,
        meta: timbre_client_kernel::EntityMetadata::default(),
    }
}

fn empty_catalog(seq: u64) -> CatalogSyncPage {
    CatalogSyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        artists: Vec::new(),
        albums: Vec::new(),
        tracks: Vec::new(),
        tombstones: Vec::new(),
    }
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

fn caps_with_entities() -> Capabilities {
    Capabilities {
        protocol: "timbre-v1".to_owned(),
        server_version: "0.1.0".to_owned(),
        auth_modes: Vec::new(),
        modules: vec!["entities".to_owned(), "providers".to_owned()],
        transcode_codecs: Vec::new(),
        max_page_limit: 500,
    }
}

#[test]
fn entities_drains_before_playlists_and_hydrates_cache_miss_remote_tracks() {
    let srv = ServerId::new("fed-srv").unwrap();
    let tr_synced = TrackId::new("alpha~t1").unwrap();
    let tr_miss = TrackId::new("alpha~t2").unwrap();
    let pl_id = PlaylistId::new("pl-fed").unwrap();
    let summary = playlist_summary("pl-fed", "Federated Mix", 10_000);

    let cache = FakeCache::default();
    let backend = FakeBackend::default();
    backend.set_capabilities(caps_with_entities());
    backend.set_playlist(Playlist {
        summary: summary.clone(),
        track_ids: vec![tr_synced.clone(), tr_miss.clone()],
    });
    backend.set_batch_entity(entity("alpha~t2", "Fetched On Demand", 9));

    // Round 1: entities only.
    backend.push_sync(SyncResponse {
        catalog: None,
        playlists: None,
        activity: None,
        entities: Some(EntitySyncPage {
            latest_seq: 1,
            next_cursor: SyncCursor::Delta(1),
            has_more: false,
            reset_required: false,
            upserts: vec![entity("alpha~t1", "Synced First", 1)],
            tombstones: Vec::new(),
            aliases: Vec::new(),
        }),
    });
    // Round 2: catalog + playlists + activity (entities_since must be None).
    backend.push_sync(SyncResponse {
        catalog: Some(empty_catalog(1)),
        playlists: Some(PlaylistSyncPage {
            playlists: vec![summary],
            ..empty_playlists(1)
        }),
        activity: Some(empty_activity(
            1,
            Some(PlayQueue {
                track_ids: vec![tr_miss.clone()],
                current_index: Some(0),
                position_ms: 0,
                changed_by: "desk".to_owned(),
                changed_at_ms: 100,
            }),
        )),
        entities: None,
    });

    let report = SyncCoordinator::default()
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("federated sync succeeds");
    assert_eq!(report.entities_pages, 1);
    assert_eq!(report.entities_cursor, SyncCursor::Delta(1));
    assert_eq!(report.playlists_hydrated, 1);

    let reqs = backend.seen_requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].entities_since, Some(SyncCursor::START));
    assert_eq!(reqs[0].catalog_since, None);
    assert_eq!(reqs[0].playlists_since, None);
    assert_eq!(reqs[1].entities_since, None);
    assert_eq!(reqs[1].playlists_since, Some(SyncCursor::START));

    // Cache-miss alpha~t2 was fetched via entities_batch and persisted locally.
    let batch_calls = backend.batch_fetches.lock().unwrap();
    assert_eq!(batch_calls.as_slice(), &[vec!["alpha~t2".to_owned()]]);
    assert!(cache.federated_entity(&srv, "alpha~t1").unwrap().is_some());
    assert_eq!(
        cache
            .federated_entity(&srv, "alpha~t2")
            .unwrap()
            .unwrap()
            .title,
        "Fetched On Demand"
    );
    assert_eq!(
        cache.playlist(&srv, &pl_id).unwrap().unwrap().track_ids,
        vec![tr_synced, tr_miss]
    );
}

#[test]
fn entities_reset_required_uses_mark_and_sweep_without_blanking_mid_bootstrap() {
    let srv = ServerId::new("fed-reset").unwrap();
    let cache = FakeCache::default();
    let backend = FakeBackend::default();
    backend.set_capabilities(caps_with_entities());

    cache
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 5,
                next_cursor: SyncCursor::Delta(5),
                has_more: false,
                reset_required: false,
                upserts: vec![entity("alpha~stale", "Stale", 5)],
                tombstones: Vec::new(),
                aliases: Vec::new(),
            },
            Some(1),
        )
        .unwrap();

    // Round 1: server asks for entities reset.
    backend.push_sync(SyncResponse {
        catalog: None,
        playlists: None,
        activity: None,
        entities: Some(EntitySyncPage {
            latest_seq: 10,
            next_cursor: SyncCursor::START,
            has_more: false,
            reset_required: true,
            upserts: Vec::new(),
            tombstones: Vec::new(),
            aliases: Vec::new(),
        }),
    });
    // Round 2: rebuilt entity snapshot.
    backend.push_sync(SyncResponse {
        catalog: None,
        playlists: None,
        activity: None,
        entities: Some(EntitySyncPage {
            latest_seq: 10,
            next_cursor: SyncCursor::Delta(10),
            has_more: false,
            reset_required: false,
            upserts: vec![entity("alpha~fresh", "Fresh", 10)],
            tombstones: Vec::new(),
            aliases: Vec::new(),
        }),
    });
    // Round 3: catalog/playlists/activity.
    backend.push_sync(SyncResponse {
        catalog: Some(empty_catalog(1)),
        playlists: Some(empty_playlists(1)),
        activity: Some(empty_activity(1, None)),
        entities: None,
    });

    let report = SyncCoordinator::default()
        .sync_all(&srv, &backend, &cache, &NoopLogger)
        .expect("reset recovery succeeds");
    assert_eq!(report.domain_resets, 1);
    assert!(
        cache
            .federated_entity(&srv, "alpha~stale")
            .unwrap()
            .is_none()
    );
    assert!(
        cache
            .federated_entity(&srv, "alpha~fresh")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        cache.sync_cursor(&srv, SyncDomain::Entities).unwrap(),
        SyncCursor::Delta(10)
    );
}
