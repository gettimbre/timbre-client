//! Local mock HTTP server tests for `TimbreApiBackend` verifying `/api/v1`
//! routes, auth headers, CSRF JSON Content-Type, error envelopes, cursors,
//! `X-Timbre-Start-Ms`, `op_id`, and `expected_updated_at_ms` 409 conflicts.

use bytes::Bytes;
use http::{Method, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{
    ArtId, ArtworkFetch, AuthCredential, Backend, ClientMediaCaps, FavoriteKind, PatchField,
    PlaylistId, PlaylistUpdate, RecoveryKind, ScrobbleReport, Secret, StreamDecision, SyncCursor,
    SyncRequest, TrackId, TranscodeCodec, TranscodeRequest,
};
use timbre_edge_http::{HttpClient, HttpClientConfig};
use tokio::net::TcpListener;

#[derive(Clone, Debug)]
struct Recorded {
    method: String,
    uri: String,
    auth: Option<String>,
    api_key: Option<String>,
    content_type: Option<String>,
    body: String,
}

fn spawn_mock_server(rt: &tokio::runtime::Handle, log: Arc<Mutex<Vec<Recorded>>>) -> SocketAddr {
    rt.block_on(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            unreachable!();
        };
        let Ok(addr) = listener.local_addr() else {
            unreachable!();
        };
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let log = Arc::clone(&log);
                tokio::spawn(async move {
                    let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                        let log = Arc::clone(&log);
                        async move { Ok::<_, std::convert::Infallible>(handle_req(req, log).await) }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(tcp), svc)
                        .await;
                });
            }
        });
        addr
    })
}

async fn handle_req(
    req: hyper::Request<hyper::body::Incoming>,
    log: Arc<Mutex<Vec<Recorded>>>,
) -> Response<Full<Bytes>> {
    let method = req.method().clone();
    let uri = req.uri().to_string();
    let path = req.uri().path().to_owned();
    let hdr = |name: &str| {
        req.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let auth = hdr("authorization");
    let api_key = hdr("x-timbre-key");
    let content_type = hdr("content-type");
    let if_none_match = hdr("if-none-match");
    let body_bytes = req
        .into_body()
        .collect()
        .await
        .map_or_else(|_| Bytes::new(), http_body_util::Collected::to_bytes);
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Recorded {
            method: method.as_str().to_owned(),
            uri: uri.clone(),
            auth,
            api_key,
            content_type,
            body: body.clone(),
        });

    route_mock(method, &path, if_none_match.as_deref())
}

fn route_mock(method: Method, path: &str, if_none_match: Option<&str>) -> Response<Full<Bytes>> {
    match (method, path) {
        (Method::GET, "/api/v1/capabilities") => json_resp(
            StatusCode::OK,
            &json!({
                "protocol": "v1",
                "server_version": "0.1.0",
                "auth_modes": ["api_key", "bearer"],
                "modules": ["catalog", "stream", "artwork", "playlists", "activity"],
                "transcode_codecs": ["opus", "aac", "mp3"],
                "max_page_limit": 500
            }),
        ),
        (Method::GET, "/api/v1/auth/me") => json_resp(
            StatusCode::UNAUTHORIZED,
            &json!({"error": {"code": "api.unauthorized", "message": "Revoked key."}}),
        ),
        (Method::POST, "/api/v1/auth/logout") => json_resp(
            StatusCode::OK,
            &json!({"revoked": true, "device_id": "dev-1"}),
        ),
        (Method::GET, "/api/v1/sync") => json_resp(
            StatusCode::OK,
            &json!({
                "catalog": {
                    "latest_seq": 3,
                    "next_cursor": "b:1:3",
                    "has_more": true,
                    "reset_required": false,
                    "artists": [],
                    "albums": [],
                    "tracks": [],
                    "tombstones": []
                }
            }),
        ),
        (Method::POST, "/api/v1/stream/tr-1/decision") => json_resp(
            StatusCode::OK,
            &json!({
                "mode": "direct",
                "target": null,
                "reason": null,
                "source": {
                    "container": "flac",
                    "codec": "flac",
                    "bitrate_kbps": 900,
                    "sample_rate": 48000,
                    "channels": 2,
                    "bit_depth": 16,
                    "duration_ms": 2000,
                    "size": 4096
                }
            }),
        ),
        (Method::GET, "/api/v1/stream/tr-1/transcode") => Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "audio/ogg")
            .header("x-timbre-start-ms", "480")
            .header("content-length", "4")
            .body(Full::new(Bytes::from_static(b"OggS")))
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
        (Method::GET, "/api/v1/artwork/al-1") => mock_artwork(if_none_match),
        (Method::GET, "/api/v1/artwork/busy") => json_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            &json!({"error": {"code": "api.busy", "message": "Art limiter busy."}}),
        ),
        (Method::POST, "/api/v1/activity/scrobble")
        | (Method::PUT, "/api/v1/favorites/track/tr-1") => Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Full::new(Bytes::new()))
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
        (Method::PATCH, "/api/v1/playlists/pl-1") => json_resp(
            StatusCode::CONFLICT,
            &json!({"error": {"code": "playlists.conflict", "message": "Stale version."}}),
        ),
        _ => json_resp(
            StatusCode::NOT_FOUND,
            &json!({"error": {"code": "api.not_found", "message": "Not found."}}),
        ),
    }
}

fn mock_artwork(if_none_match: Option<&str>) -> Response<Full<Bytes>> {
    if if_none_match == Some("\"v1\"") {
        Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .body(Full::new(Bytes::new()))
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
    } else {
        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "image/webp")
            .header("etag", "\"v1\"")
            .header("cache-control", "private, max-age=31536000, immutable")
            .body(Full::new(Bytes::from_static(b"RIFF")))
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
    }
}

fn json_resp(status: StatusCode, value: &Value) -> Response<Full<Bytes>> {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(bytes)))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

#[test]
fn sends_auth_headers_csrf_content_type_and_maps_all_errors_accurately() {
    let http = Arc::new(
        HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    );
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_mock_server(&http.runtime_handle(), Arc::clone(&recorded));
    let base = format!("http://127.0.0.1:{}", addr.port());

    let backend = TimbreApiBackend::new(
        Arc::clone(&http),
        TimbreApiConfig::new(
            &base,
            AuthCredential::ApiKey(Secret::new("k_123".to_owned())),
        ),
    )
    .unwrap();

    // Capabilities (public, no auth header).
    let caps = backend.capabilities().unwrap();
    assert_eq!(caps.protocol, "v1");
    assert_eq!(caps.max_page_limit, 500);

    // 401 maps to AuthRevoked.
    let err401 = backend.auth_me().expect_err("401");
    assert_eq!(err401.recovery, RecoveryKind::AuthRevoked);
    assert_eq!(err401.server_code.as_deref(), Some("api.unauthorized"));

    // Logout & empty-body PUT favorite both send Content-Type: application/json.
    let out = backend.logout().unwrap();
    assert!(out.revoked);
    backend
        .set_favorite(FavoriteKind::Track, "tr-1", true)
        .unwrap();

    // 503 NEVER masks as NotFound!
    let err503 = backend
        .artwork(&ArtId::new("busy").unwrap(), Some(300), None)
        .expect_err("503");
    assert_eq!(err503.recovery, RecoveryKind::ServerUnreachable);
    assert_eq!(err503.http_status, Some(503));

    // Switch to Bearer and check Authorization header.
    backend.set_credential(AuthCredential::Bearer(Secret::new("jwt_abc".to_owned())));
    let _ = backend.auth_me();

    let log = recorded.lock().unwrap();
    assert_eq!(log[0].method, "GET");
    assert_eq!(log[0].uri, "/api/v1/capabilities");
    assert_eq!(log[0].api_key, None);
    assert_eq!(log[1].api_key.as_deref(), Some("k_123"));
    assert_eq!(log[2].content_type.as_deref(), Some("application/json"));
    assert_eq!(log[3].content_type.as_deref(), Some("application/json"));
    assert_eq!(log.last().unwrap().auth.as_deref(), Some("Bearer jwt_abc"));
}

#[test]
fn handles_sync_cursor_transcode_header_artwork_304_scrobble_op_id_and_playlist_409() {
    let http = Arc::new(
        HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    );
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_mock_server(&http.runtime_handle(), Arc::clone(&recorded));
    let base = format!("http://127.0.0.1:{}", addr.port());
    let backend = TimbreApiBackend::new(
        Arc::clone(&http),
        TimbreApiConfig::new(&base, AuthCredential::ApiKey(Secret::new("k_1".to_owned()))),
    )
    .unwrap();

    let sync = backend
        .sync(&SyncRequest {
            catalog_since: Some(SyncCursor::START),
            playlists_since: None,
            activity_since: None,
            entities_since: None,
            limit: 25,
        })
        .unwrap();
    assert_eq!(
        sync.catalog.unwrap().next_cursor,
        SyncCursor::Bootstrap {
            after_seq: 1,
            snapshot_seq: 3,
        }
    );

    let tr = TrackId::new("tr-1").unwrap();
    let dec = backend
        .stream_decision(
            &tr,
            &ClientMediaCaps {
                direct_play_codecs: vec!["flac".to_owned()],
                ..ClientMediaCaps::default()
            },
        )
        .unwrap();
    assert!(matches!(dec, StreamDecision::Direct { .. }));

    let tc = backend
        .stream_transcode(
            &tr,
            &TranscodeRequest {
                codec: TranscodeCodec::Opus,
                bitrate_kbps: Some(160),
                max_channels: None,
                max_sample_rate: None,
                offset_ms: 500,
                estimate_length: true,
            },
        )
        .unwrap();
    assert_eq!(tc.actual_start_ms, 480);
    assert_eq!(tc.data.as_slice(), b"OggS");

    let art_id = ArtId::new("al-1").unwrap();
    let first = backend.artwork(&art_id, Some(300), None).unwrap();
    assert!(matches!(
        first,
        ArtworkFetch::Bytes {
            immutable: true,
            ..
        }
    ));
    let second = backend.artwork(&art_id, Some(300), Some("\"v1\"")).unwrap();
    assert_eq!(second, ArtworkFetch::NotModified);

    backend
        .scrobble(&ScrobbleReport {
            track_id: tr.clone(),
            played_at_ms: Some(12_345),
            op_id: Some("op-dedup-1".to_owned()),
            client: None,
        })
        .unwrap();

    let pl_err = backend
        .update_playlist(
            &PlaylistId::new("pl-1").unwrap(),
            &PlaylistUpdate {
                comment: PatchField::Clear,
                expected_updated_at_ms: Some(999),
                add_track_ids: Some(vec![tr]),
                ..PlaylistUpdate::default()
            },
        )
        .expect_err("409 conflict");
    assert_eq!(pl_err.recovery, RecoveryKind::Conflict);
    assert_eq!(pl_err.server_code.as_deref(), Some("playlists.conflict"));

    let log = recorded.lock().unwrap();
    let patch_body: Value = serde_json::from_str(&log.last().unwrap().body).unwrap();
    assert!(patch_body.get("comment").is_some_and(Value::is_null));
    assert_eq!(patch_body["expected_updated_at_ms"], 999);
    let scrobble_body: Value = serde_json::from_str(&log[log.len() - 2].body).unwrap();
    assert_eq!(scrobble_body["op_id"], "op-dedup-1");
}
