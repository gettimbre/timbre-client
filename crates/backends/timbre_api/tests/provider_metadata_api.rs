//! Mock HTTP tests for provider metadata v2: item metadata projected onto
//! tracks, album-less tracks, `X-Timbre-Error-Code` on stream `HEAD`, remote
//! lyrics, and the album/artist/station/library-write provider routes.

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{
    AuthCredential, Backend, EntityKind, ExplicitStatus, PageQuery, ProviderCatalog,
    ProviderCollectionKind, RecoveryKind, Secret, StationAction, StationRequest, SyncCursor,
    SyncRequest, TrackId,
};
use timbre_edge_http::{HttpClient, HttpClientConfig};
use tokio::net::TcpListener;

#[derive(Clone)]
struct Recorded {
    method: String,
    path_and_query: String,
    content_type: Option<String>,
    body: String,
}

type Log = Arc<Mutex<Vec<Recorded>>>;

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

fn json(status: StatusCode, body: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

fn empty(status: StatusCode, headers: &[(&str, &str)]) -> Response<Full<Bytes>> {
    let mut b = Response::builder().status(status);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(Full::new(Bytes::new()))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

fn route(method: &str, path: &str) -> Response<Full<Bytes>> {
    let unavailable =
        r#"{"error":{"code":"providers.track_unavailable","message":"Preview only."}}"#;
    match (method, path) {
        ("GET", "/api/v1/providers") => json(
            StatusCode::OK,
            r#"{"providers":[{"id":"sc","display_name":"SoundCloud","version":"2","auth_kind":"oauth_pkce","health":"ready","capabilities":["search","lyrics","album","station"],"account_optional":true}]}"#.to_owned(),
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
        _ => json(
            StatusCode::NOT_FOUND,
            r#"{"error":{"code":"api.not_found","message":"unknown route"}}"#.to_owned(),
        ),
    }
}

async fn handle(req: hyper::Request<Incoming>, log: Log) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let path_and_query = req
        .uri()
        .path_and_query()
        .map_or_else(|| path.clone(), ToString::to_string);
    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = req.collect().await.map_or_else(
        |_| String::new(),
        |b| String::from_utf8_lossy(&b.to_bytes()).into_owned(),
    );
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Recorded {
            method: method.clone(),
            path_and_query,
            content_type,
            body,
        });
    route(&method, &path)
}

fn backend() -> (TimbreApiBackend, Log) {
    let Ok(client) = HttpClient::new(HttpClientConfig::default()) else {
        unreachable!("http client must build");
    };
    let http = Arc::new(client);
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let server_log = Arc::clone(&log);
    let addr = http.runtime_handle().block_on(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            unreachable!("loopback bind must succeed");
        };
        let Ok(addr) = listener.local_addr() else {
            unreachable!("bound listener has an address");
        };
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let log = Arc::clone(&server_log);
                tokio::spawn(async move {
                    let svc = service_fn(move |req| {
                        let log = Arc::clone(&log);
                        async move { Ok::<_, std::convert::Infallible>(handle(req, log).await) }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), svc)
                        .await;
                });
            }
        });
        addr
    });
    let Ok(backend) = TimbreApiBackend::new(
        http,
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{}", addr.port()),
            AuthCredential::ApiKey(Secret::new("k_1".to_owned())),
        ),
    ) else {
        unreachable!("loopback base url is valid");
    };
    (backend, log)
}

fn recorded(log: &Log) -> Vec<Recorded> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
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
            &StationRequest {
                action: StationAction::Start,
                seed: Some("sc~t.1".to_owned()),
                session: None,
                event: None,
                track: None,
                position_ms: None,
            },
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
    backend.provider_set_like("sc", "sc~t.1", false).unwrap();
    backend
        .provider_playlist_tracks("sc", "sc~p.1", &["sc~t.1".to_owned()], false)
        .unwrap();

    let reqs = recorded(&log);
    let find = |method: &str, prefix: &str| {
        reqs.iter()
            .find(|r| r.method == method && r.path_and_query.starts_with(prefix))
            .cloned()
            .unwrap_or_else(|| panic!("missing {method} {prefix}"))
    };
    assert_eq!(
        find("POST", "/api/v1/providers/sc/station").body,
        r#"{"action":"start","seed":"sc~t.1"}"#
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
    find("DELETE", "/api/v1/providers/sc/likes/sc~t.1");
    let removal = find("DELETE", "/api/v1/providers/sc/playlists/sc~p.1/tracks");
    assert_eq!(removal.body, r#"{"track_ids":["sc~t.1"]}"#);
    assert_eq!(removal.content_type.as_deref(), Some("application/json"));
}
