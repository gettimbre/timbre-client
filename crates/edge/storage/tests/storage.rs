//! Integration tests for `timbre-edge-storage`: per-server SQLite WAL mirror,
//! `ON CONFLICT DO UPDATE` offline preservation, resumable atomic bundles,
//! outbox persistence, 404-only negative art cache, search projection, and TOFU pins.

use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    AlbumId, ArtId, CacheStore, CatalogSyncPage, DeadLetterEntry, LyricsLine, LyricsTrack,
    OutboxOp, OutboxOpKind, OutboxSnapshot, OutboxTargetKind, ReplayGain, ServerId, SyncCursor,
    TofuPinStore, Track, TrackId, WordCue,
};
use timbre_edge_storage::{ArtCacheLookup, SqliteStorage, failures};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("timbre_storage_test_{tag}_{pid}_{n}"));
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::create_dir_all(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sample_track(id: &str, title: &str, validator: Option<&str>) -> Track {
    let Ok(track_id) = TrackId::new(id) else {
        unreachable!();
    };
    let Ok(album_id) = AlbumId::new("al-1") else {
        unreachable!();
    };
    Track {
        id: track_id,
        title: title.to_owned(),
        sort_name: None,
        album_id,
        album: "Midnight Echo".to_owned(),
        display_artist: "Aurora".to_owned(),
        display_album_artist: "Aurora".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2025),
        genres: vec!["Ambient".to_owned()],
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
        duration_ms: 210_000,
        size: 4096,
        bitrate_kbps: Some(980),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: Some(16),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: validator.map(str::to_owned),
        created_at_ms: 1_000,
    }
}

fn catalog_upsert(seq: u64, tracks: Vec<Track>) -> CatalogSyncPage {
    CatalogSyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        artists: Vec::new(),
        albums: Vec::new(),
        tracks,
        tombstones: Vec::new(),
    }
}

#[test]
fn isolates_servers_and_rejects_unsafe_server_ids() {
    let dir = TempDir::new("iso");
    let storage = SqliteStorage::open(dir.path()).unwrap();

    for bad in ["../escape", "BadCaps", "a/b", "dot.name", &"a".repeat(65)] {
        let id = ServerId::new(bad).unwrap();
        let err = storage.profile_dir(&id).expect_err("must reject unsafe id");
        assert_eq!(err.code, failures::INVALID_SERVER_ID);
    }

    let srv_a = ServerId::new("home_1").unwrap();
    let srv_b = ServerId::new("studio-2").unwrap();
    let tr = TrackId::new("tr-1").unwrap();
    storage
        .apply_catalog_sync(
            &srv_a,
            &catalog_upsert(1, vec![sample_track("tr-1", "A", None)]),
        )
        .unwrap();

    assert!(storage.track(&srv_a, &tr).unwrap().is_some());
    assert!(storage.track(&srv_b, &tr).unwrap().is_none());
    assert!(dir.path().join("profiles/home_1/catalog.db").exists());
    assert!(dir.path().join("profiles/studio-2/catalog.db").exists());
}

#[test]
fn resumable_download_commits_atomically_and_delete_cleans_unreferenced_blob() {
    let dir = TempDir::new("resume");
    let srv = ServerId::new("srv-1").unwrap();
    let tr_id = TrackId::new("tr-10").unwrap();
    let art_id = ArtId::new("al-10").unwrap();

    let storage = SqliteStorage::open(dir.path()).unwrap();
    storage
        .apply_catalog_sync(
            &srv,
            &catalog_upsert(1, vec![sample_track("tr-10", "First Light", Some("v1"))]),
        )
        .unwrap();
    let job = storage
        .start_or_resume_download(
            &srv,
            "job-10",
            &tr_id,
            Some(10),
            Some("\"e1\""),
            Some("v1"),
            100,
        )
        .unwrap();
    storage
        .append_download_chunk(&srv, &job.id, 0, b"hello", Some(10), Some("\"e1\""), 110)
        .unwrap();
    drop(storage);

    let reopened = SqliteStorage::open(dir.path()).unwrap();
    let resumed = reopened
        .start_or_resume_download(
            &srv,
            "job-10",
            &tr_id,
            Some(10),
            Some("\"e1\""),
            Some("v1"),
            120,
        )
        .unwrap();
    assert_eq!(resumed.bytes_done, 5);
    reopened
        .append_download_chunk(
            &srv,
            &resumed.id,
            5,
            b"world",
            Some(10),
            Some("\"e1\""),
            130,
        )
        .unwrap();
    let committed = reopened
        .commit_download_bundle(&srv, &resumed.id, Some(art_id), &[], 200)
        .unwrap();
    assert_eq!(committed.bytes, 10);
    assert!(reopened.download_job(&srv, &tr_id).unwrap().is_none());
    assert_eq!(
        reopened.read_offline_blob(&srv, &tr_id).unwrap().as_deref(),
        Some(b"helloworld".as_slice())
    );

    let blob_path = reopened
        .profile_dir(&srv)
        .unwrap()
        .join("blobs")
        .join(format!("{}.blob", committed.blob_sha256));
    assert!(blob_path.exists());
    reopened.delete_offline_track(&srv, &tr_id).unwrap();
    assert!(!reopened.has_offline_track(&srv, &tr_id).unwrap());
    assert!(!blob_path.exists());
}

#[test]
fn on_conflict_update_preserves_offline_bundle_and_flags_stale_on_validator_change() {
    let dir = TempDir::new("stale");
    let srv = ServerId::new("srv-1").unwrap();
    let tr_id = TrackId::new("tr-11").unwrap();
    let storage = SqliteStorage::open(dir.path()).unwrap();

    storage
        .apply_catalog_sync(
            &srv,
            &catalog_upsert(1, vec![sample_track("tr-11", "Dawn", Some("v1"))]),
        )
        .unwrap();
    let job = storage
        .start_or_resume_download(
            &srv,
            "job-11",
            &tr_id,
            Some(4),
            Some("\"e1\""),
            Some("v1"),
            100,
        )
        .unwrap();
    storage
        .append_download_chunk(&srv, &job.id, 0, b"flac", Some(4), Some("\"e1\""), 110)
        .unwrap();
    let lyrics = vec![LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![LyricsLine {
            start_ms: Some(1_000),
            text: "Hello world".to_owned(),
            words: vec![WordCue {
                start_ms: 1_000,
                text: "Hello ".to_owned(),
            }],
        }],
    }];
    storage
        .commit_download_bundle(&srv, &job.id, None, &lyrics, 200)
        .unwrap();

    // Same validator preserves bundle and keeps stale == false.
    storage
        .apply_catalog_sync(
            &srv,
            &catalog_upsert(2, vec![sample_track("tr-11", "Dawn Remaster", Some("v1"))]),
        )
        .unwrap();
    assert!(!storage.offline_bundle(&srv, &tr_id).unwrap().unwrap().stale);

    // Changed validator preserves bundle and sets stale == true.
    storage
        .apply_catalog_sync(
            &srv,
            &catalog_upsert(3, vec![sample_track("tr-11", "Dawn HiRes", Some("v2"))]),
        )
        .unwrap();
    let bundle = storage.offline_bundle(&srv, &tr_id).unwrap().unwrap();
    assert!(bundle.stale);
    assert_eq!(bundle.lyrics, lyrics);
}

#[test]
fn persists_outbox_tofu_pins_and_search_without_decoding_payload_json() {
    let dir = TempDir::new("outbox_search");
    let srv = ServerId::new("srv-main").unwrap();
    let storage = Arc::new(SqliteStorage::open(dir.path()).unwrap());

    let snap = OutboxSnapshot {
        next_seq: 5,
        pending: vec![OutboxOp {
            seq: 2,
            kind: OutboxOpKind::Scrobble {
                track_id: TrackId::new("tr-1").unwrap(),
                played_at_ms: 9_999,
                op_id: "scb-1".to_owned(),
            },
            attempts: 1,
        }],
        dead_letter: vec![DeadLetterEntry {
            op: OutboxOp {
                seq: 1,
                kind: OutboxOpKind::SetFavorite {
                    kind: OutboxTargetKind::Track,
                    id: "gone".to_owned(),
                    starred: true,
                },
                attempts: 0,
            },
            reason: "404".to_owned(),
        }],
    };
    storage.save_outbox(&srv, &snap).unwrap();
    assert_eq!(storage.load_outbox(&srv).unwrap(), snap);

    let pins = storage.tofu_pin_store(srv.clone()).unwrap();
    pins.save_pin("127.0.0.1:4533", &"ab".repeat(32), 500)
        .unwrap();
    assert_eq!(
        pins.pin_for("127.0.0.1:4533").as_deref(),
        Some("ab".repeat(32).as_str())
    );

    storage
        .apply_catalog_sync(
            &srv,
            &catalog_upsert(1, vec![sample_track("tr-s", "Звёздный", None)]),
        )
        .unwrap();
    let db_path = storage.profile_dir(&srv).unwrap().join("catalog.db");
    let raw_conn = Connection::open(&db_path).unwrap();
    raw_conn
        .execute(
            "UPDATE tracks SET payload_json = '{not-json' WHERE id = 'tr-s'",
            [],
        )
        .unwrap();
    let entries = storage.load_search_entries(&srv).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].norm_title, "звездный");
}

#[test]
fn art_cache_negative_caches_only_404_within_ttl_and_never_503() {
    let dir = TempDir::new("art");
    let srv = ServerId::new("srv-art").unwrap();
    let storage = SqliteStorage::open(dir.path())
        .unwrap()
        .with_negative_art_ttl_ms(1_000);

    let art_ok = ArtId::new("al-ok").unwrap();
    let art_missing = ArtId::new("al-404").unwrap();
    let art_busy = ArtId::new("al-503").unwrap();

    storage
        .put_artwork(
            &srv,
            &art_ok,
            300,
            b"\x89PNG",
            "image/png",
            Some("\"a1\""),
            10_000,
        )
        .unwrap();
    assert_eq!(
        storage.lookup_artwork(&srv, &art_ok, 300, 10_500).unwrap(),
        ArtCacheLookup::Hit {
            data: b"\x89PNG".to_vec(),
            content_type: "image/png".to_owned(),
            etag: Some("\"a1\"".to_owned()),
        }
    );

    storage
        .record_artwork_http_error(&srv, &art_missing, 300, Some(404), 10_000)
        .unwrap();
    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_missing, 300, 10_500)
            .unwrap(),
        ArtCacheLookup::NegativeNotFound
    );
    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_missing, 300, 11_500)
            .unwrap(),
        ArtCacheLookup::Miss { etag: None }
    );

    storage
        .record_artwork_http_error(&srv, &art_busy, 300, Some(503), 10_000)
        .unwrap();
    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_busy, 300, 10_100)
            .unwrap(),
        ArtCacheLookup::Miss { etag: None }
    );
}
