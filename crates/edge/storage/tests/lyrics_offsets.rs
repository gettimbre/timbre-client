//! Per-track lyrics timing offset SQLite persistence and v2 -> v3 migration tests.

use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{CacheStore, ServerId, TrackId};
use timbre_edge_storage::{CURRENT_SCHEMA_VERSION, SqliteStorage};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "timbre-lyrics-offset-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[test]
fn lyrics_offsets_persist_across_reopen_clamp_and_delete_on_reset() {
    let root = temp_dir("persist");
    let srv_a = ServerId::new("srv-a").unwrap();
    let srv_b = ServerId::new("srv-b").unwrap();
    let t1 = TrackId::new("tr-1").unwrap();
    let t2 = TrackId::new("soundcloud~99").unwrap();

    {
        let storage = SqliteStorage::open(&root).unwrap();
        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t1).unwrap(), 0);

        storage.set_lyrics_offset_ms(&srv_a, &t1, 750, 100).unwrap();
        storage
            .set_lyrics_offset_ms(&srv_a, &t2, -25_000, 101)
            .unwrap();
        storage
            .set_lyrics_offset_ms(&srv_b, &t1, -500, 102)
            .unwrap();

        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t1).unwrap(), 750);
        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t2).unwrap(), -15_000);
        assert_eq!(storage.lyrics_offset_ms(&srv_b, &t1).unwrap(), -500);
    }

    // Reopen from disk to confirm durability across client restarts.
    {
        let storage = SqliteStorage::open(&root).unwrap();
        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t1).unwrap(), 750);
        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t2).unwrap(), -15_000);
        assert_eq!(storage.lyrics_offset_ms(&srv_b, &t1).unwrap(), -500);

        // Resetting to 0 deletes the row cleanly.
        storage.set_lyrics_offset_ms(&srv_a, &t1, 0, 200).unwrap();
        assert_eq!(storage.lyrics_offset_ms(&srv_a, &t1).unwrap(), 0);
    }

    let db_path = root.join("profiles").join("srv-a").join("catalog.db");
    let conn = Connection::open(&db_path).unwrap();
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM lyrics_offsets", [], |row| row.get(0))
        .unwrap();
    assert_eq!(remaining, 1);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v2_to_v3_migration_adds_lyrics_offsets_without_touching_existing_tables() {
    let root = temp_dir("v2_to_v3");
    let srv = ServerId::new("srv-v2").unwrap();
    let profile_dir = root.join("profiles").join(srv.as_str());
    std::fs::create_dir_all(profile_dir.join("blobs")).unwrap();
    std::fs::create_dir_all(profile_dir.join("art")).unwrap();
    let db_path = profile_dir.join("catalog.db");

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sync_state (domain TEXT PRIMARY KEY, cursor TEXT NOT NULL, latest_seq INTEGER NOT NULL);
             INSERT INTO sync_state VALUES ('catalog', '77', 77);
             PRAGMA user_version = 2;",
        )
        .unwrap();
    }

    let storage = SqliteStorage::open(&root).unwrap();
    let tr = TrackId::new("tr-v2").unwrap();
    assert_eq!(storage.lyrics_offset_ms(&srv, &tr).unwrap(), 0);
    storage
        .set_lyrics_offset_ms(&srv, &tr, -1_250, 500)
        .unwrap();
    assert_eq!(storage.lyrics_offset_ms(&srv, &tr).unwrap(), -1_250);

    let conn = Connection::open(&db_path).unwrap();
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    let cursor: String = conn
        .query_row(
            "SELECT cursor FROM sync_state WHERE domain = 'catalog'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cursor, "77");

    let _ = std::fs::remove_dir_all(&root);
}
