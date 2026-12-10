//! Live end-to-end verification against a real `timbre.exe` server instance.

mod e2e_support;

use e2e_support::{
    ChildGuard, TempDir, find_timbre_bin, make_valid_flac, reserve_local_port, run_timbre_cli,
};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{
    AuthCredential, Backend, CacheStore, ClientMediaCaps, PlaylistCreate, PlaylistUpdate,
    RecoveryKind, ScrobbleReport, Secret, ServerId, StreamDecision, StreamHead, SyncCursor,
    SyncDomain, SyncRequest, TrackId, TranscodeCodec, TranscodeRequest,
};
use timbre_edge_http::{HttpClient, HttpClientConfig};
use timbre_edge_storage::SqliteStorage;

struct LiveServer {
    _tmp: TempDir,
    _proc: ChildGuard,
    backend: TimbreApiBackend,
    storage: SqliteStorage,
    flac_bytes: Vec<u8>,
}

fn boot_live_server() -> LiveServer {
    let bin = find_timbre_bin().unwrap_or_default();
    assert!(
        !bin.as_os_str().is_empty() && bin.exists(),
        "set TIMBRE_BIN to a built timbre server binary to run this ignored E2E test (got '{}')",
        bin.display()
    );

    let tmp = TempDir::new("timbre_live_e2e");
    let data_dir = tmp.path().join("server_data");
    let client_dir = tmp.path().join("client_data");
    let music_dir = tmp.path().join("music").join("Aurora").join("First Light");
    std::fs::create_dir_all(&music_dir).ok();
    std::fs::create_dir_all(&data_dir).ok();

    let flac_bytes = make_valid_flac(48_000, 2, 2);
    std::fs::write(music_dir.join("01 - Dawn.flac"), &flac_bytes).ok();
    std::fs::write(
        music_dir.join("01 - Dawn.lrc"),
        "[00:00.50]Lead <00:01.00>into <00:01.50>light\n",
    )
    .ok();

    let port = reserve_local_port();
    let cfg_path = tmp.path().join("timbre.toml");
    let toml_path = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let cfg = format!(
        "[server]\ndata_dir = \"{}\"\n\n[http]\nlisten = [\"127.0.0.1:{port}\"]\n\n[library]\nroots = [\"{}\"]\n\n[tls]\nenabled = false\n",
        toml_path(&data_dir),
        toml_path(&tmp.path().join("music")),
    );
    std::fs::write(&cfg_path, cfg).ok();

    let _ = run_timbre_cli(&bin, &cfg_path, &["user", "add", "alice"]);
    let _ = run_timbre_cli(&bin, &cfg_path, &["user", "grant", "alice", "api.listen"]);
    let issued = run_timbre_cli(&bin, &cfg_path, &["device", "issue", "alice", "e2e-desk"]);
    let api_key = issued
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('{'))
        .map_or_default(str::to_owned);
    assert!(!api_key.is_empty(), "device issue printed no key: {issued}");
    let _ = run_timbre_cli(&bin, &cfg_path, &["scan"]);

    let stderr_path = tmp.path().join("server_stderr.log");
    let Ok(stderr_file) = std::fs::File::create(&stderr_path) else {
        unreachable!();
    };
    let Ok(child) = Command::new(&bin)
        .arg("--config")
        .arg(&cfg_path)
        .arg("serve")
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
    else {
        unreachable!();
    };
    let proc = ChildGuard::new(child);

    let Ok(http) = HttpClient::new(HttpClientConfig {
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    }) else {
        unreachable!();
    };
    let Ok(backend) = TimbreApiBackend::new(
        Arc::new(http),
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{port}"),
            AuthCredential::ApiKey(Secret::new(api_key)),
        ),
    ) else {
        unreachable!();
    };

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ready = false;
    while Instant::now() < deadline {
        if backend.capabilities().is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !ready {
        let stderr_log = std::fs::read_to_string(&stderr_path).unwrap_or_default();
        assert!(
            ready,
            "timbre server failed to become ready on port {port}\nstderr:\n{stderr_log}"
        );
    }
    let Ok(storage) = SqliteStorage::open(&client_dir) else {
        unreachable!();
    };
    LiveServer {
        _tmp: tmp,
        _proc: proc,
        backend,
        storage,
        flac_bytes,
    }
}

fn sync_all_pages(backend: &TimbreApiBackend, storage: &SqliteStorage, srv: &ServerId) -> usize {
    let mut cat = storage
        .sync_cursor(srv, SyncDomain::Catalog)
        .unwrap_or(SyncCursor::START);
    let mut pl = storage
        .sync_cursor(srv, SyncDomain::Playlists)
        .unwrap_or(SyncCursor::START);
    let mut act = storage
        .sync_cursor(srv, SyncDomain::Activity)
        .unwrap_or(SyncCursor::START);
    let (mut cat_more, mut pl_more, mut act_more) = (true, true, true);
    let mut pages = 0usize;
    while cat_more || pl_more || act_more {
        let Ok(resp) = backend.sync(&SyncRequest {
            catalog_since: cat_more.then_some(cat),
            playlists_since: pl_more.then_some(pl),
            activity_since: act_more.then_some(act),
            entities_since: None,
            limit: 1,
        }) else {
            unreachable!();
        };
        pages += 1;
        if let Some(p) = resp.catalog {
            let _ = storage.apply_catalog_sync(srv, &p);
            cat = p.next_cursor;
            cat_more = p.has_more;
        } else {
            cat_more = false;
        }
        if let Some(p) = resp.playlists {
            let _ = storage.apply_playlists_sync(srv, &p);
            pl = p.next_cursor;
            pl_more = p.has_more;
        } else {
            pl_more = false;
        }
        if let Some(p) = resp.activity {
            let _ = storage.apply_activity_sync(srv, &p);
            act = p.next_cursor;
            act_more = p.has_more;
        } else {
            act_more = false;
        }
    }
    pages
}

fn verify_stream_and_offline(live: &LiveServer, srv: &ServerId, track_id: &TrackId) {
    let dec = live
        .backend
        .stream_decision(
            track_id,
            &ClientMediaCaps {
                direct_play_codecs: vec!["flac".to_owned(), "opus".to_owned()],
                transcode_targets: vec![TranscodeCodec::Opus],
                ..ClientMediaCaps::default()
            },
        )
        .ok();
    assert!(matches!(dec, Some(StreamDecision::Direct { .. })));

    let Ok(StreamHead::Bytes {
        total_size, etag, ..
    }) = live.backend.stream_head(track_id)
    else {
        unreachable!();
    };
    let expected_len = u64::try_from(live.flac_bytes.len()).unwrap_or(0);
    assert_eq!(total_size, expected_len);
    let mid = expected_len / 2;

    let Ok(c1) = live
        .backend
        .stream_range(track_id, 0, mid - 1, etag.as_deref())
    else {
        unreachable!();
    };
    let Ok(c2) = live
        .backend
        .stream_range(track_id, mid, expected_len - 1, etag.as_deref())
    else {
        unreachable!();
    };
    let Ok(job) = live.storage.start_or_resume_download(
        srv,
        "live-job-1",
        track_id,
        Some(expected_len),
        etag.as_deref(),
        None,
        1_000,
    ) else {
        unreachable!();
    };
    assert!(
        live.storage
            .append_download_chunk(
                srv,
                &job.id,
                0,
                &c1.data,
                Some(expected_len),
                c1.etag.as_deref(),
                1_010
            )
            .is_ok()
    );
    assert!(
        live.storage
            .append_download_chunk(
                srv,
                &job.id,
                mid,
                &c2.data,
                Some(expected_len),
                c2.etag.as_deref(),
                1_020
            )
            .is_ok()
    );
    assert!(
        live.storage
            .commit_download_bundle(srv, &job.id, None, &[], 1_030)
            .is_ok()
    );
    assert_eq!(
        live.storage
            .read_offline_blob(srv, track_id)
            .ok()
            .flatten()
            .as_deref(),
        Some(live.flac_bytes.as_slice())
    );

    let Ok(transcoded) = live.backend.stream_transcode(
        track_id,
        &TranscodeRequest {
            codec: TranscodeCodec::Opus,
            bitrate_kbps: Some(160),
            max_channels: None,
            max_sample_rate: None,
            offset_ms: 500,
            estimate_length: false,
        },
    ) else {
        unreachable!();
    };
    assert!(transcoded.data.starts_with(b"OggS"));
    assert!(transcoded.actual_start_ms > 0);
}

#[test]
#[ignore = "runs against real timbre.exe; set TIMBRE_BIN or default ../timbre/target/debug/timbre.exe"]
fn live_timbre_server_api_v1_end_to_end() {
    let live = boot_live_server();
    let srv = ServerId::new("live-e2e").unwrap();

    // 1. Capabilities + Auth/Me.
    let caps = live.backend.capabilities().expect("capabilities");
    assert_eq!(caps.protocol, "v1");
    let me = live.backend.auth_me().expect("auth/me");
    assert_eq!(me.user, "alice");
    assert!(me.can_revoke_device);

    // 2. Multi-page sync -> SQLite mirror -> load_search_entries.
    assert!(sync_all_pages(&live.backend, &live.storage, &srv) >= 1);
    let entries = live.storage.load_search_entries(&srv).unwrap();
    assert_eq!(entries.len(), 1);
    let track_id = entries[0].id.clone();

    // 3. Enhanced LRC leading text preserved.
    let lyrics = live.backend.lyrics(&track_id).expect("lyrics");
    assert_eq!(lyrics.len(), 1);
    assert_eq!(lyrics[0].lines[0].words[0].text, "Lead ");
    assert_eq!(lyrics[0].lines[0].words[0].start_ms, 500);

    // 4. Direct decision + resumable Range/If-Range offline bundle + Opus 160 transcode seek.
    verify_stream_and_offline(&live, &srv, &track_id);

    // 5. Idempotent scrobble with identical op_id twice -> play_count == 1.
    let scrobble = ScrobbleReport {
        track_id: track_id.clone(),
        played_at_ms: Some(1_700_000_000_000),
        op_id: Some("e2e-op-idempotent-1".to_owned()),
        client: Some("e2e-test".to_owned()),
    };
    live.backend.scrobble(&scrobble).expect("scrobble 1");
    live.backend.scrobble(&scrobble).expect("scrobble 2");
    let act_delta = live
        .backend
        .sync(&SyncRequest {
            catalog_since: None,
            playlists_since: None,
            activity_since: Some(SyncCursor::START),
            entities_since: None,
            limit: 50,
        })
        .expect("activity sync");
    let stats = act_delta
        .activity
        .unwrap()
        .track_plays
        .into_iter()
        .find(|s| s.track_id == track_id)
        .expect("track play stats");
    assert_eq!(stats.play_count, 1);

    // 6. Playlist create + PATCH with stale expected_updated_at_ms -> 409 playlists.conflict.
    let created = live
        .backend
        .create_playlist(&PlaylistCreate {
            name: "E2E Mix".to_owned(),
            comment: Some("initial".to_owned()),
            public: false,
            track_ids: vec![track_id],
        })
        .expect("create playlist");
    let conflict = live
        .backend
        .update_playlist(
            &created.id,
            &PlaylistUpdate {
                name: Some("Stale Edit".to_owned()),
                expected_updated_at_ms: Some(created.updated_at_ms.saturating_sub(1)),
                ..PlaylistUpdate::default()
            },
        )
        .expect_err("stale expected_updated_at_ms must conflict");
    assert_eq!(conflict.http_status, Some(409));
    assert_eq!(conflict.recovery, RecoveryKind::Conflict);
    assert_eq!(conflict.server_code.as_deref(), Some("playlists.conflict"));

    // 7. POST /api/v1/auth/logout revokes key -> next auth_me fails 401 AuthRevoked.
    let logout = live.backend.logout().expect("logout");
    assert!(logout.revoked);
    let revoked_err = live
        .backend
        .auth_me()
        .expect_err("must fail 401 after logout");
    assert_eq!(revoked_err.http_status, Some(401));
    assert_eq!(revoked_err.recovery, RecoveryKind::AuthRevoked);
}
