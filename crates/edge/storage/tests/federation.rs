//! Behavioral tests for schema v1->v2 migration, federated entities mirror,
//! mark-and-sweep bootstrap, non-cascading tombstones, alias resolution, and `pa~*` artwork.

use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    ArtId, AudioFormat, CacheStore, Delivery, EntityAlias, EntityKind, EntityMetadata,
    EntitySourceLink, EntitySyncPage, EntityTombstone, FavoriteKind, FederatedEntity, Loudness,
    PlayQueue, Playlist, PlaylistId, PlaylistSummary, PreviewInfo, ProviderArtist, ServerId,
    SyncCursor, SyncDomain, TrackId,
};
use timbre_edge_storage::{ArtCacheLookup, CURRENT_SCHEMA_VERSION, SqliteStorage};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "timbre_storage_fed_{label}_{}_{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn remote_entity(id: &str, title: &str, rev: u64, seq: u64) -> FederatedEntity {
    let (source, native) = id.split_once('~').unwrap_or(("alpha", id));
    FederatedEntity {
        id: id.to_owned(),
        kind: EntityKind::Track,
        title: title.to_owned(),
        artists: vec![ProviderArtist {
            id: format!("{source}~ar1"),
            name: "Signal Artist".to_owned(),
            role: Some("featured".to_owned()),
        }],
        album_ref: Some(format!("{source}~al1")),
        album_name: Some("Signal Album".to_owned()),
        duration_ms: Some(215_000),
        isrc: Some("USRC17607839".to_owned()),
        art_id: Some("pa~0123456789abcdef0123456789abcdef".to_owned()),
        explicit: Some(false),
        track_number: Some(2),
        disc_number: Some(1),
        year: Some(2025),
        region: Some("US".to_owned()),
        playable_formats: vec!["opus".to_owned()],
        provider_liked: Some(true),
        rev,
        seq,
        sources: vec![EntitySourceLink {
            source: source.to_owned(),
            native: native.to_owned(),
            delivery: Delivery::Timed,
            origin: "origin".to_owned(),
            confidence: 100,
            quality_hint: Some("opus 160".to_owned()),
        }],
        unavailable: None,
        meta: EntityMetadata {
            release_date: Some("2025-03-14".to_owned()),
            genres: vec!["Ambient".to_owned()],
            bpm: Some(122),
            loudness: Some(Loudness {
                replay_gain_db: Some(-7.25),
                peak: Some(0.98),
                lufs: None,
            }),
            preview: Some(PreviewInfo {
                is_preview: true,
                full_duration_ms: Some(215_000),
            }),
            formats: vec![AudioFormat {
                codec: "opus".to_owned(),
                bitrate_kbps: Some(160),
                sample_rate_hz: Some(48_000),
                bit_depth: None,
                lossless: Some(false),
            }],
            has_lyrics: Some(true),
            ext_json: Some(r#"{"waveform":"w1"}"#.to_owned()),
            ..EntityMetadata::default()
        },
    }
}

#[test]
fn v1_to_v2_migration_resets_playlists_and_activity_while_preserving_catalog() {
    let root = temp_dir("v1_to_v2");
    let srv = ServerId::new("srv-v1").unwrap();
    let profile_dir = root.join("profiles").join(srv.as_str());
    std::fs::create_dir_all(profile_dir.join("blobs")).unwrap();
    std::fs::create_dir_all(profile_dir.join("art")).unwrap();
    let db_path = profile_dir.join("catalog.db");

    // Seed a real v1 database with catalog, playlists, and activity cursors.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sync_state (domain TEXT PRIMARY KEY, cursor TEXT NOT NULL, latest_seq INTEGER NOT NULL);
             CREATE TABLE artists (id TEXT PRIMARY KEY, name TEXT NOT NULL, sort_name TEXT, album_count INTEGER NOT NULL, cover_art_id TEXT, payload_json TEXT NOT NULL);
             CREATE TABLE albums (id TEXT PRIMARY KEY, title TEXT NOT NULL, artist_id TEXT, artist_name TEXT NOT NULL, year INTEGER, track_count INTEGER NOT NULL, duration_ms INTEGER NOT NULL, cover_art_id TEXT, payload_json TEXT NOT NULL);
             CREATE TABLE tracks (id TEXT PRIMARY KEY, album_id TEXT NOT NULL, title TEXT NOT NULL, artist_name TEXT NOT NULL, album_title TEXT NOT NULL, duration_ms INTEGER NOT NULL, track_number INTEGER, disc_number INTEGER, validator TEXT, container TEXT, codec TEXT, cover_art_id TEXT, payload_json TEXT NOT NULL);
             CREATE TABLE playlists (id TEXT PRIMARY KEY, name TEXT NOT NULL, updated_at_ms INTEGER NOT NULL, track_count INTEGER NOT NULL, hydrated_updated_at_ms INTEGER, payload_json TEXT NOT NULL);
             CREATE TABLE playlist_tracks (playlist_id TEXT NOT NULL, position INTEGER NOT NULL, track_id TEXT NOT NULL, PRIMARY KEY (playlist_id, position));
             CREATE TABLE favorites (kind TEXT NOT NULL, entity_id TEXT NOT NULL, starred_at_ms INTEGER NOT NULL, PRIMARY KEY (kind, entity_id));
             INSERT INTO sync_state VALUES ('catalog', '42', 42);
             INSERT INTO sync_state VALUES ('playlists', '12', 12);
             INSERT INTO sync_state VALUES ('activity', '99', 99);
             INSERT INTO playlists VALUES ('pl-1', 'Mix', 1000, 1, 1000, '{\"id\":\"pl-1\",\"name\":\"Mix\",\"owner\":\"u\",\"updated_at_ms\":1000}');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }

    let storage = SqliteStorage::open(&root).unwrap();
    assert_eq!(CURRENT_SCHEMA_VERSION, 5);
    // Catalog cursor must remain intact; playlists & activity must reset to START.
    assert_eq!(
        storage.sync_cursor(&srv, SyncDomain::Catalog).unwrap(),
        SyncCursor::Delta(42)
    );
    assert_eq!(
        storage.sync_cursor(&srv, SyncDomain::Playlists).unwrap(),
        SyncCursor::START
    );
    assert_eq!(
        storage.sync_cursor(&srv, SyncDomain::Activity).unwrap(),
        SyncCursor::START
    );
    // Playlist hydration timestamp must be cleared so remote tracks re-hydrate.
    let pl1 = PlaylistId::new("pl-1").unwrap();
    assert_eq!(storage.unhydrated_playlists(&srv).unwrap(), vec![pl1]);

    // Fresh entities table is usable immediately after migration.
    let ent = remote_entity("alpha~t1", "Signal", 1, 1);
    storage.upsert_federated_entity(&srv, &ent).unwrap();
    assert_eq!(
        storage.federated_entity(&srv, "alpha~t1").unwrap(),
        Some(ent)
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mark_and_sweep_bootstrap_preserves_rows_mid_bootstrap_and_sweeps_stale_on_finish() {
    let root = temp_dir("mark_sweep");
    let srv = ServerId::new("srv-ms").unwrap();
    let storage = SqliteStorage::open(&root).unwrap();

    // Seed initial generation 1 rows.
    let old = remote_entity("alpha~stale", "Old Track", 1, 1);
    let keep = remote_entity("alpha~keep", "Kept Track v1", 1, 2);
    storage
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 2,
                next_cursor: SyncCursor::Delta(2),
                has_more: false,
                reset_required: false,
                upserts: vec![old.clone(), keep],
                tombstones: Vec::new(),
                aliases: Vec::new(),
            },
            Some(1),
        )
        .unwrap();
    storage.finish_entities_bootstrap(&srv, 1).unwrap();

    // Reset entities domain: rows must stay readable during multi-page bootstrap.
    storage.reset_domain(&srv, SyncDomain::Entities).unwrap();
    assert!(
        storage
            .federated_entity(&srv, "alpha~stale")
            .unwrap()
            .is_some()
    );

    // Page 1 of bootstrap gen 2 updates alpha~keep; alpha~stale is still visible mid-bootstrap.
    let keep_v2 = remote_entity("alpha~keep", "Kept Track v2", 2, 10);
    storage
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 11,
                next_cursor: SyncCursor::Bootstrap {
                    after_seq: 10,
                    snapshot_seq: 11,
                },
                has_more: true,
                reset_required: false,
                upserts: vec![keep_v2.clone()],
                tombstones: Vec::new(),
                aliases: Vec::new(),
            },
            Some(2),
        )
        .unwrap();
    assert!(
        storage
            .federated_entity(&srv, "alpha~stale")
            .unwrap()
            .is_some()
    );

    // Page 2 adds alpha~fresh; finishing bootstrap sweeps alpha~stale only.
    let fresh = remote_entity("alpha~fresh", "Fresh Track", 1, 11);
    storage
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 11,
                next_cursor: SyncCursor::Delta(11),
                has_more: false,
                reset_required: false,
                upserts: vec![fresh.clone()],
                tombstones: Vec::new(),
                aliases: Vec::new(),
            },
            Some(2),
        )
        .unwrap();
    storage.finish_entities_bootstrap(&srv, 2).unwrap();

    assert!(
        storage
            .federated_entity(&srv, "alpha~stale")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        storage.federated_entity(&srv, "alpha~keep").unwrap(),
        Some(keep_v2)
    );
    assert_eq!(
        storage.federated_entity(&srv, "alpha~fresh").unwrap(),
        Some(fresh)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn entity_aliases_resolve_on_entity_and_track_lookup() {
    let root = temp_dir("alias_lookup");
    let srv = ServerId::new("srv-alias").unwrap();
    let storage = SqliteStorage::open(&root).unwrap();

    let tr_alias = TrackId::new("alpha~old").unwrap();
    let ent_canon = remote_entity("beta~canon", "Merged Song", 1, 2);
    storage
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 2,
                next_cursor: SyncCursor::Delta(2),
                has_more: false,
                reset_required: false,
                upserts: vec![ent_canon.clone()],
                tombstones: Vec::new(),
                aliases: vec![EntityAlias {
                    seq: 2,
                    from_id: "alpha~old".to_owned(),
                    to_id: "beta~canon".to_owned(),
                }],
            },
            None,
        )
        .unwrap();

    assert_eq!(
        storage.federated_entity(&srv, "alpha~old").unwrap(),
        Some(ent_canon)
    );
    let resolved_track = storage.track(&srv, &tr_alias).unwrap().expect("track");
    assert_eq!(resolved_track.title, "Merged Song");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn entity_tombstones_never_cascade_into_playlists_favorites_or_queue() {
    let root = temp_dir("tomb_non_cascade");
    let srv = ServerId::new("srv-ta").unwrap();
    let storage = SqliteStorage::open(&root).unwrap();

    let tr_remote = TrackId::new("alpha~t1").unwrap();
    storage
        .upsert_federated_entity(&srv, &remote_entity("alpha~t1", "Remote Song", 1, 1))
        .unwrap();

    // Seed playlist, favorite, and play_queue referencing alpha~t1.
    let pl_id = PlaylistId::new("pl-mix").unwrap();
    storage
        .save_hydrated_playlist(
            &srv,
            &Playlist {
                summary: PlaylistSummary {
                    id: pl_id.clone(),
                    name: "Hybrid".to_owned(),
                    comment: None,
                    owner: "u".to_owned(),
                    public: false,
                    song_count: 1,
                    duration_ms: 215_000,
                    created_at_ms: 100,
                    updated_at_ms: 200,
                },
                track_ids: vec![tr_remote.clone()],
            },
        )
        .unwrap();
    storage
        .set_local_favorite(&srv, FavoriteKind::Track, tr_remote.as_str(), true, 500)
        .unwrap();
    storage
        .save_local_play_queue(
            &srv,
            &PlayQueue {
                track_ids: vec![tr_remote.clone()],
                current_index: Some(0),
                position_ms: 5_000,
                changed_by: "desk".to_owned(),
                changed_at_ms: 500,
            },
        )
        .unwrap();

    // Tombstoning alpha~t1 drops ONLY federated_entities; playlist/favorites/queue survive.
    storage
        .apply_entities_sync(
            &srv,
            &EntitySyncPage {
                latest_seq: 3,
                next_cursor: SyncCursor::Delta(3),
                has_more: false,
                reset_required: false,
                upserts: Vec::new(),
                tombstones: vec![EntityTombstone {
                    seq: 3,
                    id: "alpha~t1".to_owned(),
                }],
                aliases: Vec::new(),
            },
            None,
        )
        .unwrap();
    assert!(
        storage
            .federated_entity(&srv, "alpha~t1")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        storage.playlist(&srv, &pl_id).unwrap().unwrap().track_ids,
        vec![tr_remote.clone()]
    );
    assert_eq!(
        storage.play_queue(&srv).unwrap().unwrap().track_ids,
        vec![tr_remote.clone()]
    );
    let (_, fav_tracks) = storage.list_favorites(&srv).unwrap();
    assert_eq!(fav_tracks.len(), 1);
    assert_eq!(fav_tracks[0].id, tr_remote);
    assert!(fav_tracks[0].title.contains("Unavailable"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn remote_artwork_pa_ids_persist_in_disk_art_cache() {
    let root = temp_dir("pa_art");
    let srv = ServerId::new("srv-art").unwrap();
    let storage = SqliteStorage::open(&root).unwrap();
    let art_id = ArtId::new("pa~0123456789abcdef0123456789abcdef").unwrap();
    storage
        .put_artwork(
            &srv,
            &art_id,
            256,
            b"png-bytes",
            "image/png",
            Some("\"e1\""),
            999,
        )
        .unwrap();
    assert!(matches!(
        storage.lookup_artwork(&srv, &art_id, 256, 1000).unwrap(),
        ArtCacheLookup::Hit { data, .. } if data == b"png-bytes"
    ));
    let _ = std::fs::remove_dir_all(&root);
}
