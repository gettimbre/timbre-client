//! Tests for browse ordering (shared `catalog_sort_key` across albums and
//! artists, empty-artist tracks last, and recently played album queries).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{
    ActivitySyncPage, Album, AlbumId, AlbumSort, Artist, ArtistId, CacheStore, CatalogSyncPage,
    Credit, Fallible, ReplayGain, ServerId, SyncCursor, Track, TrackId, TrackPlayStats,
};
use timbre_edge_storage::SqliteStorage;

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn temp_root(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("timbre_order_{tag}_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn make_artist(id: ArtistId, name: &str) -> Artist {
    Artist {
        id,
        name: name.to_owned(),
        sort_name: None,
        order_name: name.to_ascii_lowercase(),
        musicbrainz_id: None,
        roles: vec!["artist".to_owned()],
        album_count: 1,
        cover_art_id: None,
    }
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
    artist: &str,
    credit: Credit,
) -> Track {
    Track {
        id,
        title: title.to_owned(),
        sort_name: None,
        album_id,
        album: album.to_owned(),
        display_artist: artist.to_owned(),
        display_album_artist: "Radiohead".to_owned(),
        display_composer: String::new(),
        credits: vec![credit],
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2000),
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
        created_at_ms: 1_000,
    }
}

fn apply_play_stats(
    storage: &SqliteStorage,
    srv: &ServerId,
    low: TrackId,
    high: TrackId,
) -> Fallible {
    storage.apply_activity_sync(
        srv,
        &ActivitySyncPage {
            latest_seq: 1,
            next_cursor: SyncCursor::Delta(1),
            has_more: false,
            reset_required: false,
            stars: Vec::new(),
            ratings: Vec::new(),
            track_plays: vec![
                TrackPlayStats {
                    track_id: low,
                    play_count: 1,
                    last_played_at_ms: Some(1_000),
                },
                TrackPlayStats {
                    track_id: high,
                    play_count: 3,
                    last_played_at_ms: Some(5_000),
                },
            ],
            bookmarks: Vec::new(),
            play_queue: None,
            tombstones: Vec::new(),
        },
    )
}

#[test]
fn name_sort_places_non_alpha_last_and_tracks_sort_empty_artists_last() {
    let root = temp_root("ordering");
    let storage = SqliteStorage::open(&root).expect("open storage");
    let srv = ServerId::new("lan-order").expect("server id");
    let ar1 = ArtistId::new("ar-1").expect("ar");
    let credit = Credit {
        artist_id: ar1.clone(),
        artist_name: "Radiohead".to_owned(),
        role: "albumartist".to_owned(),
        sub_role: None,
        join_phrase: String::new(),
    };
    let al_sym = AlbumId::new("al-sym").expect("id");
    let al_num = AlbumId::new("al-num").expect("id");
    let al_alpha = AlbumId::new("al-alpha").expect("id");
    let al_dollar = AlbumId::new("al-dollar").expect("id");
    let tr_empty = TrackId::new("tr-empty").expect("id");
    let tr_tagged = TrackId::new("tr-tagged").expect("id");

    let page = CatalogSyncPage {
        latest_seq: 1,
        next_cursor: SyncCursor::Delta(1),
        has_more: false,
        reset_required: false,
        artists: vec![
            make_artist(ArtistId::new("ar-dots").expect("ar"), "........"),
            make_artist(ArtistId::new("ar-num").expect("ar"), "2Pac"),
            make_artist(ar1, "$uicideboy$"),
        ],
        albums: vec![
            make_album(al_sym.clone(), "!", 2020, 1_000, credit.clone()),
            make_album(al_num.clone(), "1989", 2014, 2_000, credit.clone()),
            make_album(al_alpha.clone(), "OK Computer", 1997, 3_000, credit.clone()),
            make_album(al_dollar.clone(), "$uicide", 2018, 2_500, credit.clone()),
        ],
        tracks: vec![
            make_track(
                tr_empty.clone(),
                al_sym.clone(),
                "Full Album Rip",
                "!",
                "",
                credit.clone(),
            ),
            make_track(
                tr_tagged.clone(),
                al_alpha.clone(),
                "Airbag",
                "OK Computer",
                "Radiohead",
                credit,
            ),
        ],
        tombstones: Vec::new(),
    };
    storage
        .apply_catalog_sync(&srv, &page)
        .expect("apply catalog");

    let albums = storage.list_albums(&srv, AlbumSort::Name).expect("albums");
    let album_ids: Vec<&AlbumId> = albums.iter().map(|a| &a.id).collect();
    assert_eq!(album_ids, vec![&al_alpha, &al_dollar, &al_num, &al_sym]);

    let artists = storage.list_artists(&srv).expect("artists");
    let artist_names: Vec<&str> = artists.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(artist_names, vec!["$uicideboy$", "2Pac", "........"]);

    let tracks = storage.list_tracks(&srv, 10, 0).expect("tracks");
    let track_ids: Vec<&TrackId> = tracks.iter().map(|t| &t.id).collect();
    assert_eq!(track_ids, vec![&tr_tagged, &tr_empty]);

    apply_play_stats(&storage, &srv, tr_empty, tr_tagged).expect("apply activity");
    let recent = storage.recent_albums(&srv, 4).expect("recent albums");
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].id, al_alpha);
    assert_eq!(recent[1].id, al_sym);

    let _ = std::fs::remove_dir_all(&root);
}
