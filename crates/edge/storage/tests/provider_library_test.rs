//! Integration tests for schema migration to v5, generational provider library
//! caching, mix section persistence, and per-provider unlink cleanup.

use rusqlite::Connection;
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{
    Delivery, EntityKind, EntityMetadata, Mix, MixKind, MixSection, MixSectionState,
    ProviderCollectionKind, ProviderItem, ServerId,
};
use timbre_edge_storage::{CURRENT_SCHEMA_VERSION, SqliteStorage};

#[expect(clippy::unwrap_used, reason = "integration test helper")]
fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "timbre_storage_provider_lib_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn item(id: &str, kind: EntityKind, title: &str) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        kind,
        title: title.to_owned(),
        artists: Vec::new(),
        album_ref: None,
        album_name: None,
        duration_ms: None,
        isrc: None,
        art_id: None,
        explicit: None,
        track_number: None,
        disc_number: None,
        year: None,
        delivery: Delivery::Bytes,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
    }
}

#[test]
fn v3_database_migrates_to_v5_and_keeps_existing_data() {
    let dir = temp_dir("v3_migrate");
    let server = ServerId::new("srv_main").unwrap();
    let profile_dir = dir.join("profiles").join("srv_main");
    std::fs::create_dir_all(&profile_dir).unwrap();
    let db_path = profile_dir.join("catalog.db");

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE artists (id TEXT PRIMARY KEY, name TEXT NOT NULL, sort_name TEXT, album_count INTEGER NOT NULL, cover_art_id TEXT, payload_json TEXT NOT NULL);
             CREATE TABLE lyrics_offsets (track_id TEXT PRIMARY KEY, offset_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
             INSERT INTO artists (id, name, sort_name, album_count, cover_art_id, payload_json)
               VALUES ('ar-1', 'Kept Artist', NULL, 2, NULL, '{}');
             INSERT INTO lyrics_offsets (track_id, offset_ms, updated_at_ms)
               VALUES ('tr-1', 150, 1000);
             PRAGMA user_version = 3;",
        )
        .unwrap();
    }

    let storage = SqliteStorage::open(&dir).unwrap();
    assert_eq!(CURRENT_SCHEMA_VERSION, 5);
    assert_eq!(
        storage
            .list_provider_library_items(&server, ProviderCollectionKind::SavedAlbums)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        storage.load_mix_sections(&server).unwrap().sections.len(),
        0
    );

    let conn = Connection::open(&db_path).unwrap();
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 5);
    let artist_name: String = conn
        .query_row("SELECT name FROM artists WHERE id = 'ar-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(artist_name, "Kept Artist");
    let offset_ms: i64 = conn
        .query_row(
            "SELECT offset_ms FROM lyrics_offsets WHERE track_id = 'tr-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(offset_ms, 150);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn interrupted_pass_keeps_old_rows_and_complete_pass_sweeps_removed_items() {
    let dir = temp_dir("gen_sweep");
    let server = ServerId::new("srv_gen").unwrap();
    let storage = SqliteStorage::open(&dir).unwrap();
    let kind = ProviderCollectionKind::LikedTracks;

    let gen1 = storage
        .begin_provider_library_generation(&server, "tidal", kind)
        .unwrap();
    storage
        .put_provider_library_page(
            &server,
            "tidal",
            kind,
            gen1,
            0,
            &[
                item("tidal~t.1", EntityKind::Track, "One"),
                item("tidal~t.2", EntityKind::Track, "Two"),
            ],
        )
        .unwrap();
    storage
        .commit_provider_library_generation(&server, "tidal", kind, gen1, 1000)
        .unwrap();

    // Start a second pass that updates t.2 and adds t.3, then abort before commit.
    let gen2 = storage
        .begin_provider_library_generation(&server, "tidal", kind)
        .unwrap();
    assert!(gen2 > gen1);
    storage
        .put_provider_library_page(
            &server,
            "tidal",
            kind,
            gen2,
            0,
            &[
                item("tidal~t.2", EntityKind::Track, "Two Renamed"),
                item("tidal~t.3", EntityKind::Track, "Three"),
            ],
        )
        .unwrap();

    let visible: Vec<(String, String)> = storage
        .list_provider_library_items(&server, kind)
        .unwrap()
        .into_iter()
        .map(|i| (i.id, i.title))
        .collect();
    let row = |id: &str, title: &str| (id.to_owned(), title.to_owned());
    assert_eq!(
        visible,
        [row("tidal~t.1", "One"), row("tidal~t.2", "Two")],
        "an unfinished pass must not show"
    );

    // A complete gen3 without `t.1` must sweep it and the uncommitted `t.3`.
    let gen3 = storage
        .begin_provider_library_generation(&server, "tidal", kind)
        .unwrap();
    assert!(gen3 > gen2);
    storage
        .put_provider_library_page(
            &server,
            "tidal",
            kind,
            gen3,
            0,
            &[item("tidal~t.2", EntityKind::Track, "Two Updated")],
        )
        .unwrap();
    storage
        .commit_provider_library_generation(&server, "tidal", kind, gen3, 2000)
        .unwrap();

    let after = storage.list_provider_library_items(&server, kind).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, "tidal~t.2");
    assert_eq!(after[0].title, "Two Updated");

    let _ = std::fs::remove_dir_all(&dir);
}

#[expect(clippy::unwrap_used, reason = "integration test helper")]
fn seed_saved_album(storage: &SqliteStorage, server: &ServerId, provider: &str, id: &str) {
    let kind = ProviderCollectionKind::SavedAlbums;
    let generation = storage
        .begin_provider_library_generation(server, provider, kind)
        .unwrap();
    storage
        .put_provider_library_page(
            server,
            provider,
            kind,
            generation,
            0,
            &[item(id, EntityKind::Album, "Album")],
        )
        .unwrap();
    storage
        .commit_provider_library_generation(server, provider, kind, generation, 1000)
        .unwrap();
}

#[test]
fn mix_sections_replace_only_ok_and_unlink_clears_single_provider() {
    let dir = temp_dir("unlink");
    let server = ServerId::new("srv_unlink").unwrap();
    let storage = SqliteStorage::open(&dir).unwrap();

    seed_saved_album(&storage, &server, "yandex", "yandex~al.1");
    seed_saved_album(&storage, &server, "tidal", "tidal~al.1");

    storage
        .store_mix_sections(
            &server,
            &[
                MixSection {
                    provider: "yandex".to_owned(),
                    provider_name: "Yandex Music".to_owned(),
                    state: MixSectionState::Ok,
                    error: None,
                    mixes: vec![Mix {
                        kind: MixKind::Station,
                        item: item("yandex~st.wave", EntityKind::Playlist, "My Wave"),
                    }],
                },
                MixSection {
                    provider: "tidal".to_owned(),
                    provider_name: "TIDAL".to_owned(),
                    state: MixSectionState::Ok,
                    error: None,
                    mixes: vec![Mix {
                        kind: MixKind::Playlist,
                        item: item("tidal~mix.1", EntityKind::Playlist, "My Mix 1"),
                    }],
                },
            ],
            1000,
        )
        .unwrap();

    // A failed refresh must not overwrite the stored yandex section.
    storage
        .store_mix_sections(
            &server,
            &[MixSection {
                provider: "yandex".to_owned(),
                provider_name: "Yandex Music".to_owned(),
                state: MixSectionState::Failed,
                error: Some("timeout".to_owned()),
                mixes: Vec::new(),
            }],
            2000,
        )
        .unwrap();
    let feed = storage.load_mix_sections(&server).unwrap();
    assert_eq!(feed.sections.len(), 2);
    assert_eq!(feed.sections[0].mixes.len(), 1);
    assert_eq!(feed.oldest_fetched_at_ms, Some(1000));

    // Unlink yandex: tidal rows stay untouched.
    assert!(storage.delete_provider_data(&server, "yandex").unwrap());
    assert!(!storage.delete_provider_data(&server, "yandex").unwrap());
    let albums = storage
        .list_provider_library_items(&server, ProviderCollectionKind::SavedAlbums)
        .unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].id, "tidal~al.1");
    let feed = storage.load_mix_sections(&server).unwrap();
    assert_eq!(feed.sections.len(), 1);
    assert_eq!(feed.sections[0].provider, "tidal");

    // Unlinked on another device: the feed says so and the stored row goes.
    storage
        .store_mix_sections(
            &server,
            &[MixSection {
                provider: "tidal".to_owned(),
                provider_name: "TIDAL".to_owned(),
                state: MixSectionState::Failed,
                error: Some("account_not_linked".to_owned()),
                mixes: Vec::new(),
            }],
            3000,
        )
        .unwrap();
    let feed = storage.load_mix_sections(&server).unwrap();
    assert_eq!(feed.sections.len(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}
