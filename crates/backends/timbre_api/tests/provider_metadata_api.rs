//! Mock HTTP tests for provider metadata v2: item metadata projected onto
//! tracks, album-less tracks, `X-Timbre-Error-Code` on stream `HEAD`, remote
//! lyrics, and the album/artist/station/library-write provider routes.

mod provider_mock;

use http::{Response, StatusCode};
use http_body_util::Full;
use provider_mock::{empty, find, json, not_found, recorded, serve};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{
    Backend, EntityKind, ExplicitStatus, PageQuery, ProviderCatalog, ProviderCollectionKind,
    RecoveryKind, StationRequest, SyncCursor, SyncRequest, TrackId,
};

const FULL_TRACK: &str = r#"{"id":"sc~t.1","kind":"track","title":"Night Drive","delivery":"bytes",
"artists":[{"id":"sc~a.1","name":"Main Act","role":"main"},{"id":"sc~a.2","name":"Guest","role":"featured"},
{"id":"sc~a.3","name":"Knob Twister","role":"producer"},{"id":"sc~a.4","name":"Pen","role":"composer"}],
"album_ref":"sc~al.9","album_name":"Drives","duration_ms":30000,"release_date":"2021-06-04",
"genres":["Synthwave"],"tags":["night","driving"],"bpm":118,"mbid":"0f5b3c1e-mbid","description":"Late mix",
"loudness":{"replay_gain_db":-6.5,"peak":0.97,"lufs":-11.2},"preview":{"is_preview":true,"full_duration_ms":241000},
"formats":[{"codec":"mp3","bitrate_kbps":128},{"codec":"opus","bitrate_kbps":64},{"codec":"flac","sample_rate_hz":44100,"bit_depth":16,"lossless":true}],
"has_lyrics":true,"has_synced_lyrics":true,"ext":{"waveform":"w"},"provider_liked":true,"region":"DE","explicit":false}"#;

const BARE_TRACK: &str =
    r#"{"id":"sc~t.2","kind":"track","title":"Loose Single","artists":[],"delivery":"bytes"}"#;

fn route(method: &str, path: &str) -> Response<Full<bytes::Bytes>> {
    let unavailable =
        r#"{"error":{"code":"providers.track_unavailable","message":"Preview only."}}"#;
    match (method, path) {
        ("GET", "/api/v1/providers") => json(
            StatusCode::OK,
            r#"{"providers":[{"id":"sc","display_name":"Stream Catalog","version":"2","auth_kind":"oauth_pkce","health":"ready","capabilities":["search","lyrics","album","station"],"account_optional":true}]}"#.to_owned(),
        ),
        ("GET", "/api/v1/providers/sc/search") => json(
            StatusCode::OK,
            format!(r#"{{"items":[{FULL_TRACK},{BARE_TRACK}],"offset":0,"limit":20,"has_more":false}}"#),
        ),
        ("GET", "/api/v1/sync") => json(
            StatusCode::OK,
            r#"{"entities":{"latest_seq":2,"next_cursor":"2","has_more":false,"reset_required":false,"upserts":[{"id":"sc~t.1","kind":"track","title":"Night Drive","genres":["Synthwave"],"bpm":118,"preview":{"is_preview":true},"seq":2,"sources":[]}]}}"#.to_owned(),
        ),
        ("GET", "/api/v1/tracks/sc~t.1/lyrics") => json(
            StatusCode::OK,
            r#"{"lyrics":[{"synced":true,"lines":[{"start_ms":1200,"text":"Headlights on","words":[]},{"start_ms":null,"text":"Outro","words":[]}]}]}"#.to_owned(),
        ),
        ("HEAD", "/api/v1/stream/sc~t.coded") => empty(
            StatusCode::CONFLICT,
            &[("x-timbre-error-code", "providers.track_unavailable")],
        ),
        ("HEAD", "/api/v1/stream/sc~t.slow") => empty(
            StatusCode::GATEWAY_TIMEOUT,
            &[("x-timbre-error-code", "plugin.timeout")],
        ),
        ("HEAD", "/api/v1/stream/sc~t.old") => empty(StatusCode::CONFLICT, &[]),
        ("GET", "/api/v1/stream/sc~t.old") => json(StatusCode::CONFLICT, unavailable.to_owned()),
        ("GET", "/api/v1/providers/sc/albums/sc~al.9") => json(
            StatusCode::OK,
            format!(r#"{{"album":{{"id":"sc~al.9","kind":"album","title":"Drives","delivery":"bytes","track_count":2}},"tracks":[{FULL_TRACK},{BARE_TRACK}]}}"#),
        ),
        ("GET", "/api/v1/providers/sc/artists/sc~a.1") => json(
            StatusCode::OK,
            format!(r#"{{"artist":{{"id":"sc~a.1","kind":"artist","title":"Main Act","delivery":"bytes","description":"Bio"}},"top_tracks":[{FULL_TRACK}],"similar":[]}}"#),
        ),
        ("POST", "/api/v1/providers/sc/station") => json(
            StatusCode::OK,
            format!(r#"{{"session":"st-1","items":[{BARE_TRACK}]}}"#),
        ),
        ("GET", "/api/v1/providers/sc/collections" | "/api/v1/providers/sc/collections/sc~al.9/items") => json(
            StatusCode::OK,
            r#"{"items":[],"offset":0,"limit":50,"has_more":false}"#.to_owned(),
        ),
        ("PUT" | "DELETE", "/api/v1/providers/sc/likes/sc~t.1")
        | ("POST" | "DELETE", "/api/v1/providers/sc/playlists/sc~p.1/tracks") => {
            empty(StatusCode::NO_CONTENT, &[])
        }
        _ => not_found(),
    }
}

fn backend() -> (TimbreApiBackend, provider_mock::Log) {
    serve(route)
}

#[test]
fn provider_metadata_reaches_track_fields() {
    let (backend, _log) = backend();
    let page = backend.provider_search("sc", "night", 20, 0).unwrap();
    let item = &page.items[0];
    assert!(item.meta.is_preview());
    assert_eq!(item.provider_liked, Some(true));
    assert_eq!(item.region.as_deref(), Some("DE"));
    assert_eq!(item.meta.ext_json.as_deref(), Some(r#"{"waveform":"w"}"#));

    let track = item.to_track().unwrap();
    assert_eq!(track.genres, vec!["Synthwave".to_owned()]);
    assert_eq!(track.moods, vec!["night".to_owned(), "driving".to_owned()]);
    assert_eq!(track.bpm, Some(118));
    assert_eq!(track.musicbrainz_id.as_deref(), Some("0f5b3c1e-mbid"));
    assert_eq!(track.comment.as_deref(), Some("Late mix"));
    assert_eq!(track.year, Some(2021));
    assert_eq!(track.explicit_status, Some(ExplicitStatus::None));
    assert_eq!(track.replay_gain.track_gain, Some(-6.5));
    assert_eq!(track.replay_gain.track_peak, Some(0.97));
    assert_eq!(track.codec.as_deref(), Some("flac"));
    assert_eq!(track.sample_rate, Some(44_100));
    assert_eq!(track.bit_depth, Some(16));
    assert_eq!(track.display_artist, "Main Act, Guest");
    assert_eq!(track.display_composer, "Pen");
    let roles: Vec<&str> = track.credits.iter().map(|c| c.role.as_str()).collect();
    assert_eq!(roles, vec!["artist", "featured", "producer", "composer"]);
    assert_eq!(track.album_id.as_str(), "sc~al.9");

    let sync = backend
        .sync(&SyncRequest {
            catalog_since: None,
            playlists_since: None,
            activity_since: None,
            entities_since: Some(SyncCursor::START),
            limit: 50,
        })
        .unwrap();
    let entity = &sync.entities.unwrap().upserts[0];
    assert_eq!(entity.meta.bpm, Some(118));
    assert!(entity.meta.is_preview());
    assert_eq!(
        entity.to_track().unwrap().genres,
        vec!["Synthwave".to_owned()]
    );

    let providers = backend.providers().unwrap();
    assert!(providers[0].account_optional);
    assert!(!providers[0].needs_link());
    assert!(providers[0].has_capability("lyrics"));
}

#[test]
fn track_without_album_ref_has_no_album() {
    let (backend, _log) = backend();
    let page = backend.provider_search("sc", "loose", 20, 0).unwrap();
    let track = page.items[1].to_track().unwrap();
    assert_ne!(track.album_id.as_str(), track.id.as_str());
    assert_eq!(track.known_album_id(), None);
    assert_eq!(track.art_seed(), "sc~t.2");
}

#[test]
fn stream_head_error_code_header_classifies_unavailable_without_probe() {
    let (backend, log) = backend();
    let err = backend
        .stream_head(&TrackId::new("sc~t.coded").unwrap())
        .expect_err("409 HEAD");
    assert_eq!(err.recovery, RecoveryKind::TrackUnavailable);
    assert_eq!(
        err.server_code.as_deref(),
        Some("providers.track_unavailable")
    );
    assert_eq!(err.http_status, Some(409));
    assert!(recorded(&log).iter().all(|r| r.method == "HEAD"));
}

#[test]
fn stream_head_plugin_timeout_is_a_source_failure_not_relink_or_outage() {
    let (backend, _log) = backend();
    let err = backend
        .stream_head(&TrackId::new("sc~t.slow").unwrap())
        .expect_err("504 HEAD");
    assert_eq!(err.recovery, RecoveryKind::Internal);
    assert_eq!(err.server_code.as_deref(), Some("plugin.timeout"));
    assert_eq!(err.http_status, Some(504));
    assert!(err.public_message.contains("did not answer in time"));
}

#[test]
fn stream_head_409_without_header_probes_body_and_is_not_drm() {
    let (backend, log) = backend();
    let err = backend
        .stream_head(&TrackId::new("sc~t.old").unwrap())
        .expect_err("409 HEAD");
    assert_eq!(err.recovery, RecoveryKind::TrackUnavailable);
    assert_eq!(err.public_message, "Preview only.");
    assert!(
        recorded(&log)
            .iter()
            .any(|r| r.method == "GET" && r.path_and_query == "/api/v1/stream/sc~t.old")
    );
}

#[test]
fn remote_track_lyrics_parse() {
    let (backend, _log) = backend();
    let lyrics = backend.lyrics(&TrackId::new("sc~t.1").unwrap()).unwrap();
    assert_eq!(lyrics.len(), 1);
    assert!(lyrics[0].synced);
    assert_eq!(lyrics[0].lines.len(), 2);
    assert_eq!(lyrics[0].lines[0].start_ms, Some(1200));
    assert_eq!(lyrics[0].lines[0].text, "Headlights on");
}

#[test]
fn provider_routes_send_expected_requests_and_parse_pages() {
    let (backend, log) = backend();

    let album = backend.provider_album("sc", "sc~al.9").unwrap();
    assert_eq!(album.album.meta.track_count, Some(2));
    assert_eq!(album.tracks.len(), 2);
    let artist = backend.provider_artist("sc", "sc~a.1").unwrap();
    assert_eq!(artist.artist.meta.description.as_deref(), Some("Bio"));
    assert_eq!(artist.top_tracks.len(), 1);
    assert_eq!(artist.albums.len(), 0);

    let batch = backend
        .provider_station(
            "sc",
            &StationRequest::start(Some(("sc~t.1".to_owned(), EntityKind::Track))),
        )
        .unwrap();
    assert_eq!(batch.session, "st-1");

    backend
        .provider_search_kinds("sc", "x", &[EntityKind::Track, EntityKind::Album], 0, 0)
        .unwrap();
    backend
        .provider_collections_of(
            "sc",
            ProviderCollectionKind::LikedTracks,
            &PageQuery::default(),
        )
        .unwrap();
    backend
        .provider_collection_items_of("sc", "sc~al.9", EntityKind::Album, &PageQuery::default())
        .unwrap();
    backend
        .provider_set_like("sc", "sc~t.1", EntityKind::Album, false)
        .unwrap();
    backend
        .provider_playlist_tracks("sc", "sc~p.1", &["sc~t.1".to_owned()], false)
        .unwrap();

    let find = |method: &str, prefix: &str| {
        find(&log, method, prefix).unwrap_or_else(|| panic!("missing {method} {prefix}"))
    };
    assert_eq!(
        find("POST", "/api/v1/providers/sc/station").body,
        r#"{"action":"start","seed":"sc~t.1","seed_kind":"track"}"#
    );
    assert_eq!(
        find("GET", "/api/v1/providers/sc/search").path_and_query,
        "/api/v1/providers/sc/search?q=x&kind=track%2Calbum"
    );
    assert_eq!(
        find("GET", "/api/v1/providers/sc/collections?").path_and_query,
        "/api/v1/providers/sc/collections?kind=liked_tracks"
    );
    assert_eq!(
        find("GET", "/api/v1/providers/sc/collections/").path_and_query,
        "/api/v1/providers/sc/collections/sc~al.9/items?kind=album"
    );
    assert_eq!(
        find("DELETE", "/api/v1/providers/sc/likes/sc~t.1").path_and_query,
        "/api/v1/providers/sc/likes/sc~t.1?kind=album"
    );
    let removal = find("DELETE", "/api/v1/providers/sc/playlists/sc~p.1/tracks");
    assert_eq!(removal.body, r#"{"track_ids":["sc~t.1"]}"#);
    assert_eq!(removal.content_type.as_deref(), Some("application/json"));
}
