//! Regression tests for offline bundle preservation across resets/tombstones,
//! atomic track-tombstone pruning, crash-safe unhydrated playlist queries,
//! Windows device-name rejection, download validation, and art cache path safety.

use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    ActivitySyncPage, AlbumId, ArtId, CacheStore, CatalogEntityKind, CatalogSyncPage,
    CatalogTombstone, PlayQueue, Playlist, PlaylistId, PlaylistSummary, PlaylistSyncPage,
    ReplayGain, ServerId, SyncCursor, SyncDomain, Track, TrackId,
};
use timbre_edge_storage::{ArtCacheLookup, SqliteStorage, failures};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> PathBuf {
    let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "timbre_storage_harden_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    let _ = std::fs::create_dir_all(&path);
    path
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        Self(temp_root(tag))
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

fn track(id: &str, validator: Option<&str>) -> Track {
    let Ok(track_id) = TrackId::new(id) else {
        unreachable!();
    };
    let Ok(album_id) = AlbumId::new("al-1") else {
        unreachable!();
    };
    Track {
        id: track_id,
        title: format!("Track {id}"),
        sort_name: None,
        album_id,
        album: "Album".to_owned(),
        display_artist: "Artist".to_owned(),
        display_album_artist: "Artist".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2025),
        genres: Vec::new(),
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
        duration_ms: 120_000,
        size: 1024,
        bitrate_kbps: Some(900),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: Some(16),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: validator.map(str::to_owned),
        created_at_ms: 100,
    }
}

fn playlist_summary(id: &str, updated_at_ms: u64) -> PlaylistSummary {
    let Ok(pl_id) = PlaylistId::new(id) else {
        unreachable!();
    };
    PlaylistSummary {
        id: pl_id,
        name: format!("Playlist {id}"),
        comment: None,
        owner: "alice".to_owned(),
        public: false,
        song_count: 2,
        duration_ms: 240_000,
        created_at_ms: 100,
        updated_at_ms,
    }
}

fn catalog_page(
    seq: u64,
    tracks: Vec<Track>,
    tombstones: Vec<CatalogTombstone>,
) -> CatalogSyncPage {
    CatalogSyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        artists: Vec::new(),
        albums: Vec::new(),
        tracks,
        tombstones,
    }
}

fn activity_with_queue(track_ids: Vec<TrackId>) -> ActivitySyncPage {
    ActivitySyncPage {
        latest_seq: 1,
        next_cursor: SyncCursor::Delta(1),
        has_more: false,
        reset_required: false,
        stars: Vec::new(),
        ratings: Vec::new(),
        track_plays: Vec::new(),
        bookmarks: Vec::new(),
        play_queue: Some(PlayQueue {
            track_ids,
            current_index: Some(0),
            position_ms: 5_000,
            changed_by: "desk".to_owned(),
            changed_at_ms: 50,
        }),
        tombstones: Vec::new(),
    }
}

#[test]
fn catalog_reset_and_tombstones_preserve_offline_blobs_and_prune_atomically() {
    let dir = TempDir::new("preserve");
    let srv = ServerId::new("srv-1").unwrap();
    let tr1 = TrackId::new("tr-1").unwrap();
    let tr2 = TrackId::new("tr-2").unwrap();
    let pl1 = PlaylistId::new("pl-1").unwrap();
    let storage = SqliteStorage::open(dir.path()).unwrap();

    storage
        .apply_catalog_sync(
            &srv,
            &catalog_page(
                1,
                vec![track("tr-1", Some("v1")), track("tr-2", Some("v1"))],
                Vec::new(),
            ),
        )
        .unwrap();

    for (job_id, tr, data) in [("j1", &tr1, b"flac-one"), ("j2", &tr2, b"flac-two")] {
        storage
            .start_or_resume_download(&srv, job_id, tr, Some(8), Some("\"e1\""), Some("v1"), 10)
            .unwrap();
        storage
            .append_download_chunk(&srv, job_id, 0, data, Some(8), Some("\"e1\""), 20)
            .unwrap();
        storage
            .commit_download_bundle(&srv, job_id, None, &[], 30)
            .unwrap();
    }

    storage
        .save_hydrated_playlist(
            &srv,
            &Playlist {
                summary: playlist_summary("pl-1", 50),
                track_ids: vec![tr1.clone(), tr2.clone()],
            },
        )
        .unwrap();
    storage
        .apply_activity_sync(&srv, &activity_with_queue(vec![tr1.clone(), tr2.clone()]))
        .unwrap();

    // 1. Catalog reset_domain MUST preserve offline_tracks rows AND .blob bytes on disk!
    storage.reset_domain(&srv, SyncDomain::Catalog).unwrap();
    assert!(storage.track(&srv, &tr1).unwrap().is_none());
    assert_eq!(
        storage.read_offline_blob(&srv, &tr1).unwrap().as_deref(),
        Some(b"flac-one".as_slice())
    );
    assert_eq!(
        storage.read_offline_blob(&srv, &tr2).unwrap().as_deref(),
        Some(b"flac-two".as_slice())
    );

    // 2. Deliver a tombstone for tr-1 via apply_catalog_sync ONLY (no separate prune call).
    storage
        .apply_catalog_sync(
            &srv,
            &catalog_page(
                2,
                vec![track("tr-1", Some("v1")), track("tr-2", Some("v1"))],
                Vec::new(),
            ),
        )
        .unwrap();
    storage
        .apply_catalog_sync(
            &srv,
            &catalog_page(
                3,
                Vec::new(),
                vec![CatalogTombstone {
                    seq: 3,
                    kind: CatalogEntityKind::Track,
                    id: "tr-1".to_owned(),
                }],
            ),
        )
        .unwrap();

    // Tombstone preserved offline blob & marked it stale, AND atomically pruned playlist + queue!
    assert_eq!(
        storage.read_offline_blob(&srv, &tr1).unwrap().as_deref(),
        Some(b"flac-one".as_slice())
    );
    assert!(storage.offline_bundle(&srv, &tr1).unwrap().unwrap().stale);
    assert!(!storage.offline_bundle(&srv, &tr2).unwrap().unwrap().stale);
    assert_eq!(
        storage.playlist(&srv, &pl1).unwrap().unwrap().track_ids,
        vec![tr2.clone()]
    );
    assert_eq!(
        storage.play_queue(&srv).unwrap().unwrap().track_ids,
        vec![tr2]
    );
}

fn playlist_page(seq: u64, summary: PlaylistSummary) -> PlaylistSyncPage {
    PlaylistSyncPage {
        latest_seq: seq,
        next_cursor: SyncCursor::Delta(seq),
        has_more: false,
        reset_required: false,
        playlists: vec![summary],
        tombstones: Vec::new(),
    }
}

#[test]
fn tracks_unhydrated_playlists_across_restarts_until_saved() {
    let dir = TempDir::new("unhydrated");
    let srv = ServerId::new("srv-pl").unwrap();
    let pl1 = PlaylistId::new("pl-1").unwrap();
    let storage = SqliteStorage::open(dir.path()).unwrap();

    storage
        .apply_playlists_sync(&srv, &playlist_page(1, playlist_summary("pl-1", 100)))
        .unwrap();
    assert_eq!(
        storage.unhydrated_playlists(&srv).unwrap(),
        vec![pl1.clone()]
    );

    storage
        .save_hydrated_playlist(
            &srv,
            &Playlist {
                summary: playlist_summary("pl-1", 100),
                track_ids: vec![TrackId::new("tr-1").unwrap()],
            },
        )
        .unwrap();
    assert_eq!(
        storage.unhydrated_playlists(&srv).unwrap(),
        Vec::<PlaylistId>::new()
    );

    // Newer updated_at_ms marks playlist unhydrated again without losing track order.
    storage
        .apply_playlists_sync(&srv, &playlist_page(2, playlist_summary("pl-1", 200)))
        .unwrap();
    assert_eq!(storage.unhydrated_playlists(&srv).unwrap(), vec![pl1]);
}

#[test]
fn hardens_server_ids_downloads_path_validation_and_missing_art_etag() {
    let dir = TempDir::new("harden");
    let storage = SqliteStorage::open(dir.path()).unwrap();

    // 1. Windows reserved device names rejected.
    for reserved in ["con", "prn", "aux", "nul", "com1", "com9", "lpt1", "lpt9"] {
        let id = ServerId::new(reserved).unwrap();
        let err = storage
            .profile_dir(&id)
            .expect_err("must reject reserved stem");
        assert_eq!(err.code, failures::INVALID_SERVER_ID);
    }

    let srv = ServerId::new("srv-dl").unwrap();
    let tr1 = TrackId::new("tr-1").unwrap();
    let tr2 = TrackId::new("tr-2").unwrap();

    // 2. Collision-free hashed temp file (safe even for job_id = "nul") & job_id conflict rejection.
    let job = storage
        .start_or_resume_download(&srv, "nul", &tr1, Some(10), Some("\"e1\""), Some("v1"), 10)
        .unwrap();
    assert_ne!(job.temp_file, "nul.part");
    assert_eq!(job.temp_file.len(), 64 + 5);

    let conflict = storage
        .start_or_resume_download(&srv, "nul", &tr2, Some(10), Some("\"e1\""), Some("v1"), 15)
        .expect_err("job_id bound to tr1 must not bind to tr2");
    assert_eq!(conflict.code, failures::DOWNLOAD_CONFLICT);

    // 3. Truncated commit rejected with DOWNLOAD_INCOMPLETE while keeping .part intact!
    storage
        .append_download_chunk(&srv, "nul", 0, b"12345", Some(10), Some("\"e1\""), 20)
        .unwrap();
    let incomplete = storage
        .commit_download_bundle(&srv, "nul", None, &[], 25)
        .expect_err("truncated download must not commit");
    assert_eq!(incomplete.code, failures::DOWNLOAD_INCOMPLETE);
    let part_path = storage
        .profile_dir(&srv)
        .unwrap()
        .join("blobs")
        .join(&job.temp_file);
    assert!(part_path.exists());

    // 4. Validator change on resume truncates .part to 0 cleanly.
    let reset = storage
        .start_or_resume_download(&srv, "nul", &tr1, Some(6), Some("\"e2\""), Some("v2"), 30)
        .unwrap();
    assert_eq!(reset.bytes_done, 0);
    assert_eq!(std::fs::metadata(&part_path).unwrap().len(), 0);
    storage
        .append_download_chunk(&srv, "nul", 0, b"abcdef", Some(6), Some("\"e2\""), 40)
        .unwrap();
    let committed = storage
        .commit_download_bundle(&srv, "nul", None, &[], 50)
        .unwrap();
    assert_eq!(committed.bytes, 6);
    assert!(!part_path.exists());

    // 5. Corrupted path-traversal blob_sha256 in SQLite is rejected before Path::join.
    let db_path = storage.profile_dir(&srv).unwrap().join("catalog.db");
    let raw = Connection::open(&db_path).unwrap();
    raw.execute(
        "UPDATE offline_tracks SET blob_sha256 = '../escape' WHERE track_id = 'tr-1'",
        [],
    )
    .unwrap();
    let corrupt_err = storage
        .read_offline_blob(&srv, &tr1)
        .expect_err("unsafe blob_sha256 must fail");
    assert_eq!(corrupt_err.code, failures::CORRUPT_RECORD);

    // 6. Deleted artwork .bin on disk returns etag: None from BOTH lookup_artwork and artwork_etag.
    let art_id = ArtId::new("al-cover").unwrap();
    storage
        .put_artwork(
            &srv,
            &art_id,
            300,
            b"\x89PNGdata",
            "image/png",
            Some("\"art-v1\""),
            100,
        )
        .unwrap();
    assert_eq!(
        storage.artwork_etag(&srv, &art_id, 300).unwrap().as_deref(),
        Some("\"art-v1\"")
    );
    let art_dir = storage.profile_dir(&srv).unwrap().join("art");
    for entry in std::fs::read_dir(&art_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) == Some("bin") {
            std::fs::remove_file(p).unwrap();
        }
    }
    assert_eq!(
        storage.lookup_artwork(&srv, &art_id, 300, 200).unwrap(),
        ArtCacheLookup::Miss { etag: None }
    );
    assert_eq!(storage.artwork_etag(&srv, &art_id, 300).unwrap(), None);
}
