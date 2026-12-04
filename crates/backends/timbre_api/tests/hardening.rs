//! Regression tests for `timbre-backend-api` hardening: bounded playlist
//! hydration, `503 library.root_invalid` and `409 library.scan_running` error
//! classification, path segment validation, 206 length verification, and
//! transcode `max_channels`/`max_sample_rate` query forwarding.

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig, failures};
use timbre_client_kernel::{
    AuthCredential, Backend, FavoriteKind, PageQuery, PlaylistId, RecoveryKind, Secret, TrackId,
    TranscodeCodec, TranscodeRequest,
};
use timbre_edge_http::{HttpClient, HttpClientConfig};
use tokio::net::TcpListener;

fn playlist_json(items: &[&str], has_more: bool, next_cursor: Option<&str>) -> String {
    json!({
        "playlist": {
            "id": "pl-1",
            "name": "Bounded",
            "owner": "alice",
            "public": false,
            "song_count": 10,
            "duration_ms": 60_000,
            "created_at_ms": 1,
            "updated_at_ms": 2
        },
        "track_ids": {
            "items": items,
            "offset": 0,
            "limit": 10,
            "total": 1000,
            "has_more": has_more,
            "next_cursor": next_cursor
        }
    })
    .to_string()
}

fn spawn_hardening_server(
    rt: &tokio::runtime::Handle,
    seen_uris: Arc<Mutex<Vec<String>>>,
) -> SocketAddr {
    let page_counter = Arc::new(AtomicUsize::new(0));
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
                let seen_uris = Arc::clone(&seen_uris);
                let page_counter = Arc::clone(&page_counter);
                tokio::spawn(async move {
                    let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                        let seen_uris = Arc::clone(&seen_uris);
                        let page_counter = Arc::clone(&page_counter);
                        async move {
                            let uri = req.uri().to_string();
                            let path = req.uri().path().to_owned();
                            seen_uris
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(uri);
                            let resp = match path.as_str() {
                                "/api/v1/playlists/pl-no-cursor" => {
                                    json_resp(StatusCode::OK, playlist_json(&["tr-1"], true, None))
                                }
                                "/api/v1/playlists/pl-stalled" => json_resp(
                                    StatusCode::OK,
                                    playlist_json(&["tr-1"], true, Some("same-cur")),
                                ),
                                "/api/v1/playlists/pl-empty" => json_resp(
                                    StatusCode::OK,
                                    playlist_json(&[], true, Some("next-cur")),
                                ),
                                "/api/v1/playlists/pl-infinite" => {
                                    let n = page_counter.fetch_add(1, Ordering::AcqRel);
                                    json_resp(
                                        StatusCode::OK,
                                        playlist_json(&["tr-1"], true, Some(&format!("c-{n}"))),
                                    )
                                }
                                "/api/v1/library/scan" => json_resp(
                                    StatusCode::CONFLICT,
                                    json!({
                                        "error": {
                                            "code": "library.scan_running",
                                            "message": "A scan is already running."
                                        }
                                    })
                                    .to_string(),
                                ),
                                "/api/v1/folders" => json_resp(
                                    StatusCode::SERVICE_UNAVAILABLE,
                                    json!({
                                        "error": {
                                            "code": "library.root_invalid",
                                            "message": "Library root is not readable."
                                        }
                                    })
                                    .to_string(),
                                ),
                                "/api/v1/stream/tr-bad-range" => Response::builder()
                                    .status(StatusCode::PARTIAL_CONTENT)
                                    .header("content-type", "audio/flac")
                                    .header("content-range", "bytes 0-9/100")
                                    .body(Full::new(Bytes::from_static(b"tiny")))
                                    .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                                "/api/v1/stream/tr-tc/transcode" => Response::builder()
                                    .status(StatusCode::OK)
                                    .header("content-type", "audio/ogg")
                                    .header("x-timbre-start-ms", "250")
                                    .body(Full::new(Bytes::from_static(b"OggS")))
                                    .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                                _ => json_resp(
                                    StatusCode::NOT_FOUND,
                                    json!({"error": {"code": "api.not_found", "message": "missing"}})
                                        .to_string(),
                                ),
                            };
                            Ok::<_, std::convert::Infallible>(resp)
                        }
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

fn json_resp(status: StatusCode, body: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

#[test]
fn bounds_playlist_hydration_against_stalled_empty_missing_cursor_and_page_limit() {
    let http = Arc::new(
        HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_hardening_server(&http.runtime_handle(), Arc::clone(&seen));
    let backend = TimbreApiBackend::new(
        http,
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{}", addr.port()),
            AuthCredential::ApiKey(Secret::new("k".to_owned())),
        ),
    )
    .unwrap();

    for id in ["pl-no-cursor", "pl-stalled", "pl-empty", "pl-infinite"] {
        let err = backend
            .playlist(&PlaylistId::new(id).unwrap())
            .expect_err("malformed pagination must error");
        assert_eq!(err.code, failures::INVALID_RESPONSE, "case {id}");
    }
}

#[test]
fn classifies_409_scan_and_503_root_invalid_validates_segments_206_len_and_transcode_caps() {
    let http = Arc::new(
        HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let addr = spawn_hardening_server(&http.runtime_handle(), Arc::clone(&seen));
    let backend = TimbreApiBackend::new(
        http,
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{}", addr.port()),
            AuthCredential::ApiKey(Secret::new("k".to_owned())),
        ),
    )
    .unwrap();

    // 409 library.scan_running MUST NOT be RecoveryKind::Conflict!
    let err_scan = backend.start_scan(false).expect_err("409 scan running");
    assert_eq!(err_scan.http_status, Some(409));
    assert_eq!(
        err_scan.server_code.as_deref(),
        Some("library.scan_running")
    );
    assert_eq!(err_scan.recovery, RecoveryKind::Internal);
    assert_eq!(err_scan.code, failures::REQUEST_REJECTED);

    // 503 library.root_invalid MUST preserve RecoveryKind::LibraryPermission!
    let err_root = backend
        .folder_roots(&PageQuery::default())
        .expect_err("503 root invalid");
    assert_eq!(err_root.http_status, Some(503));
    assert_eq!(
        err_root.server_code.as_deref(),
        Some("library.root_invalid")
    );
    assert_eq!(err_root.recovery, RecoveryKind::LibraryPermission);
    assert_eq!(err_root.code, failures::LIBRARY_PERMISSION);

    // Invalid entity_ids rejected locally before any network request.
    let before = seen.lock().unwrap().len();
    for bad in ["", ".", "..", "a b", "tr\n1"] {
        let e1 = backend
            .set_favorite(FavoriteKind::Track, bad, true)
            .expect_err("must reject invalid favorite id");
        assert_eq!(e1.code, failures::REQUEST_REJECTED);
        let e2 = backend
            .set_rating(FavoriteKind::Track, bad, Some(5))
            .expect_err("must reject invalid rating id");
        assert_eq!(e2.code, failures::REQUEST_REJECTED);
    }
    assert_eq!(seen.lock().unwrap().len(), before);

    // 206 with body length mismatching Content-Range is rejected.
    let err_range = backend
        .stream_range(&TrackId::new("tr-bad-range").unwrap(), 0, 9, None)
        .expect_err("mismatched 206 body length must fail");
    assert_eq!(err_range.code, failures::INVALID_RESPONSE);

    // Transcode forwards max_channels and max_sample_rate query params.
    let tc = backend
        .stream_transcode(
            &TrackId::new("tr-tc").unwrap(),
            &TranscodeRequest {
                codec: TranscodeCodec::Opus,
                bitrate_kbps: Some(160),
                max_channels: Some(2),
                max_sample_rate: Some(48_000),
                offset_ms: 250,
                estimate_length: true,
            },
        )
        .unwrap();
    assert_eq!(tc.actual_start_ms, 250);
    let last_uri = seen.lock().unwrap().last().cloned().unwrap();
    assert!(last_uri.contains("max_channels=2"), "uri={last_uri}");
    assert!(last_uri.contains("max_sample_rate=48000"), "uri={last_uri}");
}
