//! Integration tests for local SQLite mirror browse queries and atomic UI prefs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    Album, AlbumId, AlbumSort, Artist, ArtistId, CacheStore, CatalogSyncPage, Credit, FavoriteKind,
    InvalidId, ReplayGain, ServerId, SyncCursor, Track, TrackId,
};
use timbre_edge_storage::{ClientPrefsRecord, SavedServerRecord, SqliteStorage};

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("timbre_browse_{tag}_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn make_album(id: AlbumId, name: &str, year: u32, created: u64, credit: Credit) -> Album {
    Album {
        id,
        name: name.to_owned(),
        sort_name: None,
        order_name: name.to_ascii_lowercase(),
        display_artist: "Radiohead".to_owned(),
        credits: vec![credit],
        musicbrainz_id: None,
        release_group_id: None,
        version: None,
        release_types: vec!["Album".to_owned()],
        compilation: None,
        year: Some(year),
        original_release_date: None,
        release_date: None,
        disc_titles: Vec::new(),
        record_labels: Vec::new(),
        moods: Vec::new(),
        genres: vec!["Alternative".to_owned()],
        explicit_status: None,
        cover_art_id: None,
        song_count: 1,
        duration_ms: 210_000,
        created_at_ms: created,
    }
}

fn make_track(
    id: TrackId,
    album_id: AlbumId,
    title: &str,
    album: &str,
    year: u32,
    created: u64,
    credit: Credit,
) -> Track {
    Track {
        id,
        title: title.to_owned(),
        sort_name: None,
        album_id,
        album: album.to_owned(),
        display_artist: "Radiohead".to_owned(),
        display_album_artist: "Radiohead".to_owned(),
        display_composer: String::new(),
        credits: vec![credit],
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(year),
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
        duration_ms: 210_000,
        size: 1_024,
        bitrate_kbps: Some(900),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: Some(24),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: Some("v1".to_owned()),
        created_at_ms: created,
    }
}

fn sample_catalog() -> Result<(AlbumId, AlbumId, TrackId, TrackId, CatalogSyncPage), InvalidId> {
    let ar1 = ArtistId::new("ar-1")?;
    let al1 = AlbumId::new("al-1")?;
    let al2 = AlbumId::new("al-2")?;
    let tr1 = TrackId::new("tr-1")?;
    let tr2 = TrackId::new("tr-2")?;
    let credit = Credit {
        artist_id: ar1.clone(),
        artist_name: "Radiohead".to_owned(),
        role: "albumartist".to_owned(),
        sub_role: None,
        join_phrase: String::new(),
    };
    let page = CatalogSyncPage {
        latest_seq: 1,
        next_cursor: SyncCursor::Delta(1),
        has_more: false,
        reset_required: false,
        artists: vec![Artist {
            id: ar1,
            name: "Radiohead".to_owned(),
            sort_name: None,
            order_name: "radiohead".to_owned(),
            musicbrainz_id: None,
            roles: vec!["artist".to_owned()],
            album_count: 2,
            cover_art_id: None,
        }],
        albums: vec![
            make_album(al1.clone(), "In Rainbows", 2007, 2_000, credit.clone()),
            make_album(al2.clone(), "Kid A", 2000, 1_000, credit.clone()),
        ],
        tracks: vec![
            make_track(
                tr1.clone(),
                al1.clone(),
                "15 Step",
                "In Rainbows",
                2007,
                2_000,
                credit.clone(),
            ),
            make_track(
                tr2.clone(),
                al2.clone(),
                "Everything in Its Right Place",
                "Kid A",
                2000,
                1_000,
                credit,
            ),
        ],
        tombstones: Vec::new(),
    };
    Ok((al1, al2, tr1, tr2, page))
}

#[test]
fn mirror_browse_queries_sort_albums_and_track_favorites() {
    let root = temp_root("mirror");
    let storage = SqliteStorage::open(&root).expect("open storage");
    let srv = ServerId::new("lan-home").expect("server id");
    let (al1, al2, tr1, tr2, page) = sample_catalog().expect("valid sample catalog");
    storage
        .apply_catalog_sync(&srv, &page)
        .expect("apply catalog");

    let by_name = storage.list_albums(&srv, AlbumSort::Name).expect("albums");
    assert_eq!(by_name.len(), 2);
    assert_eq!(by_name[0].id, al1);

    let by_newest = storage
        .list_albums(&srv, AlbumSort::Newest)
        .expect("newest albums");
    assert_eq!(by_newest[0].id, al1);
    assert_eq!(by_newest[1].id, al2);

    let tracks = storage.album_tracks(&srv, &al1).expect("album tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].id, tr1);

    storage
        .set_local_favorite(&srv, FavoriteKind::Track, tr2.as_str(), true, 5_000)
        .expect("star track");
    let (fav_albums, fav_tracks) = storage.list_favorites(&srv).expect("favorites");
    assert_eq!(fav_albums.len(), 0);
    assert_eq!(fav_tracks.len(), 1);
    assert_eq!(fav_tracks[0].id, tr2);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn client_prefs_roundtrip_atomically_across_reopens() {
    let root = temp_root("prefs");
    let storage = SqliteStorage::open(&root).expect("open storage");
    let srv = ServerId::new("lan-home").expect("server id");

    let mut prefs = storage.load_client_prefs().expect("default prefs");
    assert_eq!(prefs.servers.len(), 0);
    prefs.theme = "song".to_owned();
    prefs.volume = 0.72;
    prefs.servers.push(SavedServerRecord {
        server_id: srv.as_str().to_owned(),
        name: "Home LAN".to_owned(),
        base_url: "https://127.0.0.1:4533".to_owned(),
        auth_mode: "api_key".to_owned(),
        username: Some("alex".to_owned()),
    });
    storage.save_client_prefs(&prefs).expect("save prefs");

    let reloaded: ClientPrefsRecord = storage.load_client_prefs().expect("reload prefs");
    assert_eq!(reloaded.theme, "song");
    assert!((reloaded.volume - 0.72).abs() < 1e-6);
    assert_eq!(reloaded.servers.len(), 1);
    assert_eq!(reloaded.servers[0].username.as_deref(), Some("alex"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn start_or_resume_download_resets_part_when_etag_or_size_changes_without_validator() {
    let root = temp_root("dl_reset");
    let storage = SqliteStorage::open(&root).expect("open storage");
    let srv = ServerId::new("lan-home").expect("server id");
    let (_, _, tr1, _, page) = sample_catalog().expect("sample catalog");
    storage.apply_catalog_sync(&srv, &page).expect("sync");

    let job = storage
        .start_or_resume_download(&srv, "job-1", &tr1, Some(100), Some("\"e1\""), None, 1_000)
        .expect("start download");
    let job = storage
        .append_download_chunk(&srv, &job.id, 0, b"hello", Some(100), Some("\"e1\""), 2_000)
        .expect("append chunk");
    assert_eq!(job.bytes_done, 5);

    // Changing ETag with validator=None must reset bytes_done and truncate .part.
    let reset_etag = storage
        .start_or_resume_download(&srv, "job-1", &tr1, Some(100), Some("\"e2\""), None, 3_000)
        .expect("reset on etag change");
    assert_eq!(reset_etag.bytes_done, 0);
    assert_eq!(reset_etag.etag.as_deref(), Some("\"e2\""));

    let job = storage
        .append_download_chunk(
            &srv,
            &reset_etag.id,
            0,
            b"world!",
            Some(100),
            Some("\"e2\""),
            4_000,
        )
        .expect("append after etag reset");
    assert_eq!(job.bytes_done, 6);

    // Changing total_size with same ETag and validator=None must also reset.
    let reset_size = storage
        .start_or_resume_download(&srv, "job-1", &tr1, Some(80), Some("\"e2\""), None, 5_000)
        .expect("reset on total size change");
    assert_eq!(reset_size.bytes_done, 0);
    assert_eq!(reset_size.total_bytes, Some(80));

    let _ = std::fs::remove_dir_all(&root);
}
