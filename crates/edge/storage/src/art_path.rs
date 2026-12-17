//! Read-only filesystem path lookup for cached cover artwork.

use crate::events::db_err;
use crate::offline::validate_single_filename;
use crate::store::SqliteStorage;
use rusqlite::params;
use std::path::PathBuf;
use timbre_client_kernel::{ArtId, Fallible, ServerId};

impl SqliteStorage {
    /// Return the on-disk path of the highest-resolution cached cover image for
    /// `(server, art_id)` without reading image bytes into memory.
    ///
    /// Skips negative-cached `404` entries and any row whose backing file was
    /// removed from disk.
    ///
    /// # Errors
    /// Returns a SQLite storage failure if querying `art_cache` fails.
    pub fn cached_artwork_path(
        &self,
        server: &ServerId,
        art_id: &ArtId,
    ) -> Fallible<Option<PathBuf>> {
        let profile = self.profile(server)?;
        let candidates: Vec<String> = {
            let conn = profile.lock_conn();
            let mut stmt = conn
                .prepare(
                    "SELECT file_name
                     FROM art_cache
                     WHERE art_id = ?1 AND not_found = 0 AND file_name IS NOT NULL
                     ORDER BY size_px DESC",
                )
                .map_err(|err| db_err("preparing cached_artwork_path query", &err))?;
            let rows = stmt
                .query_map(params![art_id.as_str()], |r| r.get::<_, String>(0))
                .map_err(|err| db_err("querying cached_artwork_path rows", &err))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|err| db_err("reading cached_artwork_path row", &err))?
        };

        for name in candidates {
            let safe_name = validate_single_filename(&name)?;
            let path = profile.art_dir.join(safe_name);
            if path.is_file() {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use timbre_client_kernel::NoopLogger;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "timbre-storage-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn cached_artwork_path_prefers_largest_existing_file_and_skips_missing() {
        let dir = temp_dir("art-path");
        let storage = SqliteStorage::new(&dir, Arc::new(NoopLogger)).expect("init storage");
        let srv = ServerId::new("srv-art-path").expect("server id");
        let art = ArtId::new("art-42").expect("art id");
        let missing_art = ArtId::new("art-404").expect("missing art id");

        assert_eq!(storage.cached_artwork_path(&srv, &art).expect("miss"), None);

        storage
            .put_artwork_not_found(&srv, &missing_art, 512, 100)
            .expect("put 404");
        assert_eq!(
            storage
                .cached_artwork_path(&srv, &missing_art)
                .expect("404"),
            None
        );

        storage
            .put_artwork(&srv, &art, 96, b"small-jpeg", "image/jpeg", None, 200)
            .expect("put 96");
        let small = storage
            .cached_artwork_path(&srv, &art)
            .expect("read 96")
            .expect("96 path");
        assert!(small.is_file());

        storage
            .put_artwork(&srv, &art, 512, b"hero-jpeg", "image/jpeg", None, 300)
            .expect("put 512");
        let hero = storage
            .cached_artwork_path(&srv, &art)
            .expect("read 512")
            .expect("512 path");
        assert!(hero.is_file());
        assert_ne!(hero, small);

        std::fs::remove_file(&hero).expect("remove hero file");
        let fallback = storage
            .cached_artwork_path(&srv, &art)
            .expect("fallback")
            .expect("96 fallback path");
        assert_eq!(fallback, small);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
