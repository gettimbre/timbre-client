//! Mock HTTP integration tests for federated providers, entities, capabilities header,
//! `401 providers.relink_required`, `409 stream.client_drm`, `Timed` streams, and `pa~*` artwork.

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{
    ArtId, ArtworkFetch, AuthCredential, Backend, Delivery, EntityKind, LinkCompletion, LinkStart,
    PageQuery, ProviderAuthKind, ProviderHealth, RecoveryKind, Secret, StreamHead, SyncCursor,
    SyncRequest, TrackId,
};
use timbre_edge_http::{HttpClient, HttpClientConfig, StreamConsumer};
use tokio::net::TcpListener;

struct RecordedReq {
    method: String,
    path_and_query: String,
    caps_header: Option<String>,
}

struct Discard;

impl StreamConsumer for Discard {
    fn on_chunk(&mut self, _: &[u8]) -> bool {
        true
    }
    fn on_eof(&mut self) {}
    fn on_error(&mut self, _: String) {}
}

fn build_resp(status: StatusCode, headers: &[(&str, &str)], body: Bytes) -> Response<Full<Bytes>> {
    let mut b = Response::builder().status(status);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(Full::new(body))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

fn json_resp(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    build_resp(
        status,
        &[("content-type", "application/json")],
        Bytes::from(body.to_owned()),
    )
}

fn spawn_federation_server(
    rt: &tokio::runtime::Handle,
    recorded: Arc<Mutex<Vec<RecordedReq>>>,
) -> SocketAddr {
    rt.block_on(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            unreachable!();
        };
        let Ok(addr) = listener.local_addr() else {
            unreachable!();
        };
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let rec = Arc::clone(&recorded);
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let svc = service_fn(move |req: hyper::Request<Incoming>| {
                        let rec = Arc::clone(&rec);
                        async move { Ok::<_, std::convert::Infallible>(handle(req, rec).await) }
                    });
                    let _ = http1::Builder::new().serve_connection(io, svc).await;
                });
            }
        });
        addr
    })
}

async fn handle(
    req: hyper::Request<Incoming>,
    recorded: Arc<Mutex<Vec<RecordedReq>>>,
) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let path_and_query = req
        .uri()
        .path_and_query()
        .map_or_else(|| path.clone(), ToString::to_string);
    let caps_header = req
        .headers()
        .get("x-timbre-capabilities")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let _ = req.collect().await;
    recorded
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(RecordedReq {
            method: method.clone(),
            path_and_query,
            caps_header,
        });
    route_response(method.as_str(), path.as_str())
}

fn route_response(method: &str, path: &str) -> Response<Full<Bytes>> {
    match (method, path) {
        ("GET", "/api/v1/providers") => json_resp(
            StatusCode::OK,
            r#"{"providers":[{"id":"alpha","display_name":"Alpha Audio","version":"1.0.0","auth_kind":"oauth_pkce","deliveries":["bytes","timed"],"supports_search":true,"supports_collections":true,"health":"ready","account_linked":true,"account_display":"@listener"}]}"#,
        ),
        ("POST", "/api/v1/providers/alpha/link") => json_resp(
            StatusCode::OK,
            r#"{"kind":"oauth_url","url":"https://auth.example/authorize","state":"st-1"}"#,
        ),
        ("POST", "/api/v1/providers/alpha/link/complete") => json_resp(
            StatusCode::OK,
            r#"{"id":"alpha","display_name":"Alpha Audio","version":"1.0.0","auth_kind":"oauth_pkce","deliveries":["bytes","timed"],"supports_search":true,"supports_collections":true,"health":"ready","account_linked":true,"account_display":"@listener"}"#,
        ),
        ("DELETE", "/api/v1/providers/alpha") => {
            build_resp(StatusCode::NO_CONTENT, &[], Bytes::new())
        }
        ("GET", "/api/v1/providers/alpha/search") => json_resp(
            StatusCode::OK,
            r#"{"items":[{"id":"alpha~t1","kind":"track","title":"Midnight Drift","artists":[{"id":"alpha~a1","name":"Signal"}],"album_ref":"alpha~al1","album_name":"Drift","duration_ms":210000,"art_id":"pa~0123456789abcdef0123456789abcdef","delivery":"timed","playable_formats":["opus"]}],"offset":0,"limit":25,"has_more":true,"next_cursor":"p2"}"#,
        ),
        ("GET", "/api/v1/providers/alpha/collections") => json_resp(
            StatusCode::OK,
            r#"{"items":[{"id":"alpha~c1","kind":"playlist","title":"Liked Cuts","artists":[],"delivery":"bytes","playable_formats":[]}],"offset":0,"limit":50,"has_more":false}"#,
        ),
        ("GET", "/api/v1/providers/alpha/collections/alpha~c1/items") => json_resp(
            StatusCode::OK,
            r#"{"items":[{"id":"alpha~t1","kind":"track","title":"Midnight Drift","artists":[],"delivery":"timed","playable_formats":[]}],"offset":0,"limit":50,"has_more":false}"#,
        ),
        ("GET", "/api/v1/entities") => json_resp(
            StatusCode::OK,
            r#"{"entities":[{"id":"alpha~t1","kind":"track","title":"Midnight Drift","artists":[{"id":"alpha~a1","name":"Signal"}],"duration_ms":210000,"art_id":"pa~0123456789abcdef0123456789abcdef","playable_formats":["opus"],"rev":3,"seq":7,"sources":[{"source":"alpha","native":"t1","delivery":"timed","origin":"origin","confidence":100}]}]}"#,
        ),
        ("GET", "/api/v1/sync") => json_resp(
            StatusCode::OK,
            r#"{"entities":{"latest_seq":7,"next_cursor":"7","has_more":false,"reset_required":false,"upserts":[{"id":"alpha~t1","kind":"track","title":"Midnight Drift","artists":[],"playable_formats":[],"rev":3,"seq":7,"sources":[{"source":"alpha","native":"t1","delivery":"timed","origin":"origin","confidence":100}]}],"tombstones":[{"seq":6,"id":"alpha~gone"}],"aliases":[{"seq":5,"from_id":"alpha~old","to_id":"alpha~t1"}]}}"#,
        ),
        ("HEAD", "/api/v1/stream/alpha~timed") => build_resp(
            StatusCode::OK,
            &[("accept-ranges", "none"), ("content-type", "audio/webm")],
            Bytes::new(),
        ),
        ("HEAD", "/api/v1/stream/alpha~bytes") => build_resp(
            StatusCode::OK,
            &[
                ("accept-ranges", "bytes"),
                ("content-length", "4096"),
                ("etag", "\"v1\""),
                ("content-type", "audio/ogg"),
            ],
            Bytes::new(),
        ),
        ("GET", "/api/v1/stream/alpha~timed") => build_resp(
            StatusCode::OK,
            &[
                ("content-type", "audio/webm"),
                ("x-timbre-start-ms", "40000"),
                ("x-timbre-duration-ms", "210000"),
            ],
            Bytes::from_static(b"webm-audio-bytes"),
        ),
        ("HEAD", "/api/v1/stream/alpha~drm") => build_resp(StatusCode::CONFLICT, &[], Bytes::new()),
        ("GET", "/api/v1/stream/alpha~drm") => json_resp(
            StatusCode::CONFLICT,
            r#"{"error":{"code":"stream.client_drm","message":"Track requires client-side DRM decryption."}}"#,
        ),
        ("HEAD", "/api/v1/stream/relink~t1") => {
            build_resp(StatusCode::UNAUTHORIZED, &[], Bytes::new())
        }
        ("GET", "/api/v1/stream/relink~t1" | "/api/v1/providers/relink/search") => json_resp(
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"providers.relink_required","message":"Provider session expired."}}"#,
        ),
        ("GET", "/api/v1/artwork/pa~0123456789abcdef0123456789abcdef") => build_resp(
            StatusCode::OK,
            &[("content-type", "image/jpeg"), ("etag", "\"art1\"")],
            Bytes::from_static(b"jpeg-cover"),
        ),
        _ => json_resp(
            StatusCode::NOT_FOUND,
            r#"{"error":{"code":"api.not_found","message":"unknown route"}}"#,
        ),
    }
}

#[test]
fn federation_providers_entities_and_capabilities_header() {
    let http = Arc::new(HttpClient::new(HttpClientConfig::default()).unwrap());
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_federation_server(&http.runtime_handle(), Arc::clone(&recorded));
    let base = format!("http://127.0.0.1:{}", addr.port());
    let backend = TimbreApiBackend::new(
        Arc::clone(&http),
        TimbreApiConfig::new(&base, AuthCredential::ApiKey(Secret::new("k_1".to_owned()))),
    )
    .unwrap();

    let providers = backend.providers().unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].auth_kind, ProviderAuthKind::OAuthPkce);
    assert_eq!(providers[0].health, ProviderHealth::Ready);
    assert!(providers[0].account_linked);

    let start = backend.begin_provider_link("alpha", None).unwrap();
    assert!(matches!(start, LinkStart::OAuthUrl { state, .. } if state == "st-1"));
    let completed = backend
        .complete_provider_link(
            "alpha",
            &LinkCompletion {
                method: "oauth_pkce".to_owned(),
                secret: Secret::new("code-1".to_owned()),
                state: Some("st-1".to_owned()),
            },
        )
        .unwrap();
    assert!(completed.account_linked);
    backend.unlink_provider("alpha").unwrap();

    let page = backend.provider_search("alpha", "drift", 25, 0).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].delivery, Delivery::Timed);
    assert_eq!(page.next_cursor.as_deref(), Some("p2"));

    assert_eq!(
        backend
            .provider_collections("alpha", &PageQuery::default())
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        backend
            .provider_collection_items("alpha", "alpha~c1", &PageQuery::default())
            .unwrap()
            .items
            .len(),
        1
    );

    let batch = backend
        .entities_batch(EntityKind::Track, &["alpha~t1".to_owned()])
        .unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].sources[0].delivery, Delivery::Timed);

    let sync = backend
        .sync(&SyncRequest {
            catalog_since: None,
            playlists_since: None,
            activity_since: None,
            entities_since: Some(SyncCursor::START),
            limit: 50,
        })
        .unwrap();
    let ent_page = sync.entities.expect("entities page");
    assert_eq!(ent_page.upserts.len(), 1);
    assert_eq!(ent_page.tombstones.len(), 1);
    assert_eq!(ent_page.aliases.len(), 1);

    let reqs = recorded.lock().unwrap();
    assert!(!reqs.is_empty());
    for req in reqs.iter() {
        assert_eq!(
            req.caps_header.as_deref(),
            Some("entities=1"),
            "missing X-Timbre-Capabilities on {} {}",
            req.method,
            req.path_and_query
        );
    }
}

#[test]
fn federation_streams_artwork_and_error_classifications() {
    let http = Arc::new(HttpClient::new(HttpClientConfig::default()).unwrap());
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_federation_server(&http.runtime_handle(), Arc::clone(&recorded));
    let base = format!("http://127.0.0.1:{}", addr.port());
    let backend = TimbreApiBackend::new(
        Arc::clone(&http),
        TimbreApiConfig::new(&base, AuthCredential::ApiKey(Secret::new("k_1".to_owned()))),
    )
    .unwrap();

    let timed_id = TrackId::new("alpha~timed").unwrap();
    assert!(matches!(
        backend.stream_head(&timed_id).unwrap(),
        StreamHead::Timed { .. }
    ));
    let bytes_id = TrackId::new("alpha~bytes").unwrap();
    assert!(matches!(
        backend.stream_head(&bytes_id).unwrap(),
        StreamHead::Bytes {
            total_size: 4096,
            ..
        }
    ));

    let timed_chunk = backend.stream_timed(&timed_id, 42_000).unwrap();
    assert_eq!(timed_chunk.actual_start_ms, 40_000);
    assert_eq!(timed_chunk.data, b"webm-audio-bytes");
    let opened = backend
        .open_stream_timed(&timed_id, 42_000, Arc::new(|| false), Box::new(Discard))
        .unwrap();
    assert_eq!(opened.actual_start_ms, 40_000);
    assert_eq!(opened.duration_ms, Some(210_000));

    let head_drm_err = backend
        .stream_head(&TrackId::new("alpha~drm").unwrap())
        .expect_err("empty-body HEAD 409 must classify as ClientDrm");
    assert_eq!(head_drm_err.recovery, RecoveryKind::ClientDrm);
    assert_eq!(head_drm_err.http_status, Some(409));

    let head_relink_err = backend
        .stream_head(&TrackId::new("relink~t1").unwrap())
        .expect_err("empty-body remote HEAD 401 must probe relink_required");
    assert_eq!(head_relink_err.recovery, RecoveryKind::ProviderAuthRequired);
    assert_eq!(head_relink_err.http_status, Some(401));

    let drm_err = backend
        .stream_timed(&TrackId::new("alpha~drm").unwrap(), 0)
        .expect_err("drm track must return 409 ClientDrm");
    assert_eq!(drm_err.recovery, RecoveryKind::ClientDrm);
    assert_eq!(drm_err.http_status, Some(409));

    let relink_err = backend
        .provider_search("relink", "q", 10, 0)
        .expect_err("relink_required must fail with ProviderAuthRequired");
    assert_eq!(relink_err.recovery, RecoveryKind::ProviderAuthRequired);
    assert_eq!(relink_err.http_status, Some(401));

    let art_id = ArtId::new("pa~0123456789abcdef0123456789abcdef").unwrap();
    assert!(matches!(
        backend.artwork(&art_id, Some(256), None).unwrap(),
        ArtworkFetch::Bytes { data, .. } if data == b"jpeg-cover"
    ));
}
