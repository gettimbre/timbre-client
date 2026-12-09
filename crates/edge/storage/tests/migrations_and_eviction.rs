//! Regression tests for SQLite `user_version` migrations, `#[serde(default)]`
//! payload backward compatibility, and disk artwork orphan unlinking.

use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{ArtId, ServerId};
use timbre_edge_storage::{ArtCacheLookup, CURRENT_SCHEMA_VERSION, SqliteStorage, failures};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "timbre_storage_mig_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        Self(dir)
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

#[test]
fn migrates_user_version_zero_database_and_rejects_future_schema() {
    let dir = TempDir::new("schema_ver");
    let srv = ServerId::new("srv-mig").expect("server id");
    let profile_dir = dir.path().join("profiles").join(srv.as_str());
    std::fs::create_dir_all(&profile_dir).expect("create profile dir");
    let db_path = profile_dir.join("catalog.db");

    // Simulate a legacy pre-versioning catalog.db (user_version == 0) holding a pin.
    {
        let conn = Connection::open(&db_path).expect("open legacy db");
        conn.execute_batch(include_str!("../src/schema.sql"))
            .expect("apply initial schema");
        conn.execute(
            "INSERT INTO tofu_pins (host_port, sha256_hex, pinned_at_ms)
             VALUES ('127.0.0.1:4533', 'abcd', 42)",
            [],
        )
        .expect("seed pin");
        let ver: i32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("read user_version");
        assert_eq!(ver, 0);
    }

    // Opening via SqliteStorage upgrades user_version -> CURRENT_SCHEMA_VERSION preserving data.
    let storage = SqliteStorage::open(dir.path()).expect("open storage");
    assert_eq!(
        storage
            .get_tofu_pin(&srv, "127.0.0.1:4533")
            .expect("get pin"),
        Some("abcd".to_owned())
    );
    drop(storage);

    {
        let conn = Connection::open(&db_path).expect("reopen migrated db");
        let ver: i32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("read upgraded user_version");
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        // Simulate a newer future schema that this binary cannot safely read.
        conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION + 99)
            .expect("set future version");
    }

    let storage_future = SqliteStorage::open(dir.path()).expect("open handle");
    let err = storage_future
        .get_tofu_pin(&srv, "127.0.0.1:4533")
        .expect_err("future user_version must fail closed");
    assert_eq!(err.code, failures::CORRUPT_RECORD);
}

#[test]
fn repointing_artwork_unlinks_unreferenced_file_and_keeps_shared_file() {
    let dir = TempDir::new("art_unlink");
    let srv = ServerId::new("srv-art").expect("server id");
    let art_a = ArtId::new("al-a").expect("art id a");
    let art_b = ArtId::new("al-b").expect("art id b");
    let storage = SqliteStorage::open(dir.path()).expect("open storage");

    let shared_bytes = b"shared-cover-payload-v1";
    let replacement_bytes = b"replacement-cover-payload-v2";

    // Both art_a and art_b reference the same content-addressed .bin file initially.
    storage
        .put_artwork(
            &srv,
            &art_a,
            256,
            shared_bytes,
            "image/png",
            Some("\"e1\""),
            100,
        )
        .expect("put a v1");
    storage
        .put_artwork(
            &srv,
            &art_b,
            256,
            shared_bytes,
            "image/png",
            Some("\"e1\""),
            101,
        )
        .expect("put b v1");
    let art_dir = storage.profile_dir(&srv).expect("profile dir").join("art");
    assert_eq!(std::fs::read_dir(&art_dir).expect("read dir").count(), 1);

    // Repointing art_a must NOT delete the shared file while art_b still references it.
    storage
        .put_artwork(
            &srv,
            &art_a,
            256,
            replacement_bytes,
            "image/png",
            Some("\"e2\""),
            200,
        )
        .expect("put a v2");
    assert_eq!(std::fs::read_dir(&art_dir).expect("read dir").count(), 2);
    assert!(matches!(
        storage.lookup_artwork(&srv, &art_b, 256, 201).expect("lookup b"),
        ArtCacheLookup::Hit { data, .. } if data == shared_bytes
    ));

    // Marking art_b as 404 removes the final reference to v1 and unlinks its .bin file.
    storage
        .put_artwork_not_found(&srv, &art_b, 256, 300)
        .expect("put b 404");
    assert_eq!(std::fs::read_dir(&art_dir).expect("read dir").count(), 1);
}
