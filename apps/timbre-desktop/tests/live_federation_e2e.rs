//! Live cross-process federation E2E test exercising real `timbre` server +
//! real `provider-fixture` plugin against `timbre-client`'s `TimbreApiBackend`,
//! `SyncCoordinator`, `SqliteStorage`, bounded `StreamSource`, and `SourcesUiState`.
//!
//! Run with:
//! `TIMBRE_BIN=<path> TIMBRE_FIXTURE_BIN=<path> TIMBRE_FIXTURE_SHA256=<hex> \
//!  cargo test -p timbre-desktop --test live_federation_e2e -- --ignored --nocapture`

mod fed_e2e_support;

use fed_e2e_support::{
    LiveFedEnv, TestStreamConsumer, boot_federated_server, fixture_pattern_byte,
};
use std::io::Read as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use timbre_client_core::{SyncConfig, SyncCoordinator};
use timbre_client_kernel::{
    Backend, CacheStore, Delivery, EntityKind, FavoriteKind, LinkCompletion, LinkStart, NoopLogger,
    PageQuery, PlaylistCreate, PlaylistId, RecoveryKind, Secret, StreamHead, TrackId,
    Unavailability,
};
use timbre_edge_audio_dsp::{DEFAULT_STREAM_BUFFER_BYTES, StreamSource};
use timbre_ui_gpui::app::state::SourcesUiState;

fn verify_link_and_browse(env: &LiveFedEnv) -> Result<(), String> {
    let caps = env.backend.capabilities().map_err(|e| format!("{e:?}"))?;
    assert!(caps.modules.iter().any(|m| m == "entities"));
    assert!(caps.modules.iter().any(|m| m == "providers"));

    let initial = env.backend.providers().map_err(|e| format!("{e:?}"))?;
    assert_eq!(initial.len(), 1);
    assert!(initial.first().is_some_and(|p| !p.account_linked));

    let start = env
        .backend
        .begin_provider_link("fixture", Some("oauth_pkce"))
        .map_err(|e| format!("{e:?}"))?;
    let LinkStart::OAuthUrl { state, .. } = start else {
        return Err(format!("expected OAuthUrl, got {start:?}"));
    };
    let linked = env
        .backend
        .complete_provider_link(
            "fixture",
            &LinkCompletion {
                method: "oauth_pkce".to_owned(),
                secret: Secret::new("e2e-auth-code".to_owned()),
                state: Some(state),
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    assert!(linked.account_linked);
    assert_eq!(linked.account_display.as_deref(), Some("Fixture User"));

    let search = env
        .backend
        .provider_search("fixture", "fixture", 20, 0)
        .map_err(|e| format!("{e:?}"))?;
    let find_item = |id: &str| {
        search
            .items
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("missing {id}"))
    };
    assert_eq!(find_item("fixture~t1")?.delivery, Delivery::Bytes);
    assert_eq!(find_item("fixture~t2")?.delivery, Delivery::Timed);
    assert_eq!(find_item("fixture~drm1")?.delivery, Delivery::ClientDrm);
    assert!(
        find_item("fixture~t1")?
            .art_id
            .as_deref()
            .is_some_and(|a| a.starts_with("pa~"))
    );

    let cols = env
        .backend
        .provider_collections("fixture", &PageQuery::default())
        .map_err(|e| format!("{e:?}"))?;
    assert!(cols.items.iter().any(|c| c.id == "fixture~pl1"));
    let col_items = env
        .backend
        .provider_collection_items("fixture", "pl1", &PageQuery::default())
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(col_items.items.len(), 3);
    Ok(())
}

fn verify_sync_and_streams(
    env: &LiveFedEnv,
    t1_id: &TrackId,
    t2_id: &TrackId,
    drm_id: &TrackId,
) -> Result<(PlaylistId, SourcesUiState), String> {
    let logger = NoopLogger;
    env.backend
        .set_favorite(FavoriteKind::Track, t1_id.as_str(), true)
        .map_err(|e| format!("{e:?}"))?;
    let pl = env
        .backend
        .create_playlist(&PlaylistCreate {
            name: "Federated Mix".to_owned(),
            comment: None,
            public: false,
            track_ids: vec![t1_id.clone(), t2_id.clone(), drm_id.clone()],
        })
        .map_err(|e| format!("{e:?}"))?;

    let report = SyncCoordinator::new(SyncConfig {
        sync_entities: Some(true),
        ..SyncConfig::default()
    })
    .sync_all(&env.server_id, &env.backend, &env.storage, &logger)
    .map_err(|e| format!("{e:?}"))?;
    assert!(report.entities_pages >= 1);

    let mirrored = env
        .storage
        .list_federated_entities(&env.server_id, EntityKind::Track)
        .map_err(|e| format!("{e:?}"))?;
    assert!(mirrored.iter().any(|e| e.id == "fixture~t1"));
    assert!(mirrored.iter().any(|e| e.id == "fixture~t2"));
    assert!(mirrored.iter().any(|e| e.id == "fixture~drm1"));
    let resolved_t1 = env
        .storage
        .track(&env.server_id, t1_id)
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "t1 missing from mirror".to_owned())?;
    assert_eq!(resolved_t1.title, "Fixture Track One");
    let (_, fav_tracks) = env
        .storage
        .list_favorites(&env.server_id)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        fav_tracks
            .iter()
            .any(|t| t.id == *t1_id && t.title == "Fixture Track One")
    );

    let mut ui_sources = SourcesUiState {
        providers: env.backend.providers().map_err(|e| format!("{e:?}"))?,
        ..SourcesUiState::default()
    };
    ui_sources.set_entities(mirrored, &std::collections::HashSet::new());
    assert_eq!(ui_sources.track_availability(t1_id), None);
    assert_eq!(ui_sources.track_availability(t2_id), None);
    assert_eq!(
        ui_sources.track_availability(drm_id),
        Some(Unavailability::DrmUnsupported)
    );

    verify_three_delivery_classes(env, t1_id, t2_id, drm_id)?;
    Ok((pl.id, ui_sources))
}

fn verify_three_delivery_classes(
    env: &LiveFedEnv,
    t1_id: &TrackId,
    t2_id: &TrackId,
    drm_id: &TrackId,
) -> Result<(), String> {
    let head_bytes = env
        .backend
        .stream_head(t1_id)
        .map_err(|e| format!("{e:?}"))?;
    assert!(matches!(
        head_bytes,
        StreamHead::Bytes {
            total_size: 655_360,
            ..
        }
    ));
    let chunk = env
        .backend
        .stream_range(t1_id, 1024, 3071, None)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(chunk.data.len(), 2048);
    for (i, &b) in chunk.data.iter().enumerate() {
        let pos = 1024_u64 + u64::try_from(i).map_err(|e| format!("{e}"))?;
        assert_eq!(b, fixture_pattern_byte(pos), "Bytes mismatch at pos {pos}");
    }

    let head_timed = env
        .backend
        .stream_head(t2_id)
        .map_err(|e| format!("{e:?}"))?;
    assert!(matches!(head_timed, StreamHead::Timed { .. }));
    let (writer, mut stream_src) = StreamSource::bounded_channel(None, DEFAULT_STREAM_BUFFER_BYTES);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_check = Arc::clone(&cancel);
    let opened = env
        .backend
        .open_stream_timed(
            t2_id,
            5_500,
            Arc::new(move || cancel_check.load(Ordering::Acquire)),
            Box::new(TestStreamConsumer { writer, cancel }),
        )
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(opened.actual_start_ms, 5_000);
    let mut timed_bytes = Vec::new();
    stream_src
        .read_to_end(&mut timed_bytes)
        .map_err(|e| format!("read timed stream: {e}"))?;
    assert_eq!(timed_bytes.len(), 65_536);
    for (i, &b) in timed_bytes.iter().enumerate() {
        let pos = 5_000_u64 + u64::try_from(i).map_err(|e| format!("{e}"))?;
        assert_eq!(b, fixture_pattern_byte(pos), "Timed mismatch at pos {pos}");
    }

    let Err(drm_err) = env.backend.stream_head(drm_id) else {
        return Err("DRM track must return 409".to_owned());
    };
    assert_eq!(drm_err.http_status, Some(409));
    assert_eq!(drm_err.recovery, RecoveryKind::ClientDrm);
    Ok(())
}

fn verify_unlink_and_tombstones(
    env: &LiveFedEnv,
    pl_id: &PlaylistId,
    ui_sources: &mut SourcesUiState,
    t1_id: &TrackId,
    t2_id: &TrackId,
    drm_id: &TrackId,
) -> Result<(), String> {
    let logger = NoopLogger;
    env.backend
        .unlink_provider("fixture")
        .map_err(|e| format!("{e:?}"))?;
    let _ = SyncCoordinator::new(SyncConfig {
        sync_entities: Some(true),
        ..SyncConfig::default()
    })
    .sync_all(&env.server_id, &env.backend, &env.storage, &logger)
    .map_err(|e| format!("{e:?}"))?;

    let remaining = env
        .storage
        .list_federated_entities(&env.server_id, EntityKind::Track)
        .map_err(|e| format!("{e:?}"))?;
    assert!(remaining.is_empty(), "unlink must tombstone user entities");

    let surviving_pl = env
        .storage
        .playlist(&env.server_id, pl_id)
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "playlist lost after unlink".to_owned())?;
    assert_eq!(
        surviving_pl.track_ids,
        vec![t1_id.clone(), t2_id.clone(), drm_id.clone()]
    );
    let (_, surviving_favs) = env
        .storage
        .list_favorites(&env.server_id)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        surviving_favs
            .iter()
            .any(|t| t.id == *t1_id && t.title == "Unavailable track (fixture)"),
        "unlinked favorite must render non-destructive stub"
    );

    ui_sources.providers = env.backend.providers().map_err(|e| format!("{e:?}"))?;
    ui_sources.set_entities(remaining, &std::collections::HashSet::new());
    assert_eq!(
        ui_sources.track_availability(t1_id),
        Some(Unavailability::NoAccount)
    );
    let Err(unlinked_err) = env.backend.stream_head(t1_id) else {
        return Err("unlinked remote stream_head must fail".to_owned());
    };
    assert_eq!(unlinked_err.http_status, Some(401));
    assert_eq!(unlinked_err.recovery, RecoveryKind::ProviderAuthRequired);
    Ok(())
}

#[test]
#[ignore = "requires TIMBRE_BIN, TIMBRE_FIXTURE_BIN, and TIMBRE_FIXTURE_SHA256"]
fn live_federation_link_search_sync_stream_and_unlink_end_to_end() {
    let env = boot_federated_server().expect("boot federated server");
    let t1_id = TrackId::new("fixture~t1").expect("t1 id");
    let t2_id = TrackId::new("fixture~t2").expect("t2 id");
    let drm_id = TrackId::new("fixture~drm1").expect("drm1 id");

    verify_link_and_browse(&env).expect("link and browse");
    let (pl_id, mut ui_sources) =
        verify_sync_and_streams(&env, &t1_id, &t2_id, &drm_id).expect("sync and streams");
    verify_unlink_and_tombstones(&env, &pl_id, &mut ui_sources, &t1_id, &t2_id, &drm_id)
        .expect("unlink and tombstones");
}
