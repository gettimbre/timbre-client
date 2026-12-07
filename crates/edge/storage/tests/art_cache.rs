//! Tests for offline artwork size fallback and negative-cache clearing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{ArtId, ServerId};
use timbre_edge_storage::{ArtCacheLookup, SqliteStorage};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("timbre_art_cache_test_{tag}_{pid}_{n}"));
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

#[test]
fn lookup_artwork_or_largest_returns_exact_hit_or_largest_cached_size() {
    let dir = TempDir::new("fallback");
    let srv = ServerId::new("srv-off").expect("server id");
    let art = ArtId::new("al-cover").expect("art id");
    let storage = SqliteStorage::open(dir.path()).expect("open storage");

    storage
        .put_artwork(
            &srv,
            &art,
            128,
            b"small-png",
            "image/png",
            Some("\"e128\""),
            1_000,
        )
        .expect("put 128");
    storage
        .put_artwork(
            &srv,
            &art,
            512,
            b"hero-png",
            "image/png",
            Some("\"e512\""),
            1_000,
        )
        .expect("put 512");

    // Exact match returns exact cached variant.
    assert_eq!(
        storage
            .lookup_artwork_or_largest(&srv, &art, 128, 2_000)
            .expect("lookup 128"),
        ArtCacheLookup::Hit {
            data: b"small-png".to_vec(),
            content_type: "image/png".to_owned(),
            etag: Some("\"e128\"".to_owned()),
        }
    );

    // Missing requested sizes (96px mini, 256px thumb) fall back to largest cached (512px).
    for missing_px in [96, 256] {
        assert_eq!(
            storage
                .lookup_artwork_or_largest(&srv, &art, missing_px, 2_000)
                .expect("fallback lookup"),
            ArtCacheLookup::Hit {
                data: b"hero-png".to_vec(),
                content_type: "image/png".to_owned(),
                etag: Some("\"e512\"".to_owned()),
            }
        );
    }

    // Uncached art id still reports Miss.
    let absent = ArtId::new("al-none").expect("absent art id");
    assert_eq!(
        storage
            .lookup_artwork_or_largest(&srv, &absent, 256, 2_000)
            .expect("lookup absent"),
        ArtCacheLookup::Miss { etag: None }
    );
}

#[test]
fn clear_negative_artwork_removes_404_entries_while_preserving_positive_hits() {
    let dir = TempDir::new("clear_neg");
    let srv = ServerId::new("srv-scan").expect("server id");
    let art_ok = ArtId::new("al-present").expect("ok art id");
    let art_404 = ArtId::new("al-new-cover").expect("404 art id");
    let storage = SqliteStorage::open(dir.path())
        .expect("open storage")
        .with_negative_art_ttl_ms(300_000);

    storage
        .put_artwork(
            &srv,
            &art_ok,
            256,
            b"ok-bytes",
            "image/jpeg",
            Some("\"ok\""),
            10_000,
        )
        .expect("put positive");
    storage
        .record_artwork_http_error(&srv, &art_404, 256, Some(404), 10_000)
        .expect("record 404");

    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_404, 256, 15_000)
            .expect("lookup before clear"),
        ArtCacheLookup::NegativeNotFound
    );

    storage
        .clear_negative_artwork(&srv)
        .expect("clear negative artwork");

    // Negative entry is immediately cleared even well within TTL.
    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_404, 256, 15_000)
            .expect("lookup after clear"),
        ArtCacheLookup::Miss { etag: None }
    );
    // Positive cached artwork remains intact.
    assert_eq!(
        storage
            .lookup_artwork(&srv, &art_ok, 256, 15_000)
            .expect("positive preserved"),
        ArtCacheLookup::Hit {
            data: b"ok-bytes".to_vec(),
            content_type: "image/jpeg".to_owned(),
            etag: Some("\"ok\"".to_owned()),
        }
    );
}
