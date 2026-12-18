//! Behavioral tests for `timbre_client_core::RecoveryRouter`.

use timbre_client_core::{RecoveryAction, RecoveryContext, RecoveryRouter, RecoverySurface};
use timbre_client_kernel::failure::codes;
use timbre_client_kernel::{ClientFailure, RecoveryKind, SphereMode};

#[test]
fn maps_all_six_round5_surfaces_and_never_turns_5xx_or_429_into_not_found() {
    assert_eq!(
        RecoveryRouter::classify_http(503, None),
        RecoveryKind::ServerUnreachable
    );
    assert_eq!(
        RecoveryRouter::classify_http(500, None),
        RecoveryKind::ServerUnreachable
    );
    assert_eq!(
        RecoveryRouter::classify_http(404, None),
        RecoveryKind::NotFound
    );

    let err_503 = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::NotFound,
        "Service temporarily overloaded",
    )
    .with_http_status(503);
    match RecoveryRouter::route(
        &err_503,
        &RecoveryContext {
            downloaded_tracks: 24,
            ..RecoveryContext::default()
        },
    ) {
        RecoverySurface::FullPage(page) => {
            assert_eq!(page.sphere_mode, SphereMode::Offline);
            assert!(page.actions.contains(&RecoveryAction::PlayOffline {
                downloaded_tracks: 24
            }));
        }
        other => panic!("expected FullPage offline, got {other:?}"),
    }

    let auth_err = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::AuthRevoked,
        "Device revoked",
    )
    .with_http_status(401);
    match RecoveryRouter::route(&auth_err, &RecoveryContext::default()) {
        RecoverySurface::FullPage(page) => {
            assert_eq!(page.sphere_mode, SphereMode::Locked);
            assert!(page.preserve_queue_and_playhead);
            assert!(page.actions.contains(&RecoveryAction::ReconnectDevice));
        }
        other => panic!("expected FullPage locked, got {other:?}"),
    }

    let fallback = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::StreamFallback,
        "Switched to Opus 160",
    );
    match RecoveryRouter::route(&fallback, &RecoveryContext::default()) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.sphere_mode, SphereMode::Transcoding);
            assert!(toast.actions.contains(&RecoveryAction::RetryLossless));
        }
        other => panic!("expected Toast fallback, got {other:?}"),
    }

    let perm = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::LibraryPermission,
        "2 folders skipped",
    );
    assert!(matches!(
        RecoveryRouter::route(&perm, &RecoveryContext::default()),
        RecoverySurface::Banner(b) if b.sphere_mode == SphereMode::Scanning
    ));

    let tls = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::TlsPinMismatch,
        "Verify LAN server fingerprint",
    );
    match RecoveryRouter::route(
        &tls,
        &RecoveryContext {
            tls_fingerprint: Some("AA:BB:CC".to_owned()),
            tls_cert_rotated: true,
            ..RecoveryContext::default()
        },
    ) {
        RecoverySurface::TlsDialog(dialog) => {
            assert_eq!(dialog.sphere_mode, SphereMode::Locked);
            assert_eq!(dialog.fingerprint_sha256, "AA:BB:CC");
            assert!(dialog.is_rotation);
        }
        other => panic!("expected TlsDialog, got {other:?}"),
    }

    let missing = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::NotFound,
        "Album moved",
    )
    .with_http_status(404);
    assert!(matches!(
        RecoveryRouter::route(&missing, &RecoveryContext::default()),
        RecoverySurface::FullPage(p) if p.sphere_mode == SphereMode::Drifting
    ));
}

#[test]
fn aligns_with_real_timbre_server_failure_codes_and_scan_banners() {
    assert_eq!(
        RecoveryRouter::classify_http(503, Some("auth.not_configured")),
        RecoveryKind::ServerUnreachable
    );
    assert_eq!(
        RecoveryRouter::classify_http(404, Some("auth.not_found")),
        RecoveryKind::NotFound
    );
    assert_eq!(
        RecoveryRouter::classify_http(403, Some("auth.forbidden")),
        RecoveryKind::Internal
    );
    assert_eq!(
        RecoveryRouter::classify_http(401, Some("api.unauthorized")),
        RecoveryKind::AuthRevoked
    );
    assert_eq!(
        RecoveryRouter::classify_http(401, Some("api.auth_conflict")),
        RecoveryKind::AuthRevoked
    );
    assert_eq!(
        RecoveryRouter::classify_http(401, Some("api.auth_unsupported")),
        RecoveryKind::AuthRevoked
    );
    assert_eq!(
        RecoveryRouter::classify_http(429, None),
        RecoveryKind::ServerUnreachable
    );
    assert_eq!(
        RecoveryRouter::classify_http(408, None),
        RecoveryKind::ServerUnreachable
    );
    assert_eq!(
        RecoveryRouter::classify_http(400, Some("library.root_invalid")),
        RecoveryKind::LibraryPermission
    );

    let err_429 = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::NotFound,
        "Rate limited",
    )
    .with_http_status(429);
    assert!(matches!(
        RecoveryRouter::route(&err_429, &RecoveryContext::default()),
        RecoverySurface::FullPage(p) if p.sphere_mode == SphereMode::Offline
    ));

    let err_408 = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::NotFound,
        "Request timed out",
    )
    .with_http_status(408);
    assert!(matches!(
        RecoveryRouter::route(&err_408, &RecoveryContext::default()),
        RecoverySurface::FullPage(p) if p.sphere_mode == SphereMode::Offline
    ));

    assert!(RecoveryRouter::scan_unreadable_banner(0).is_none());
    let scan_banner = RecoveryRouter::scan_unreadable_banner(3).unwrap();
    assert_eq!(scan_banner.sphere_mode, SphereMode::Scanning);
    assert!(scan_banner.message.contains("3 unreadable items"));

    // 503 library.root_invalid preserves LibraryPermission banner instead of ServerUnreachable.
    assert_eq!(
        RecoveryRouter::classify_http(503, Some("library.root_invalid")),
        RecoveryKind::LibraryPermission
    );
    let err_503_perm = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::LibraryPermission,
        "Server library root permissions prevented reading media.",
    )
    .with_http_status(503)
    .with_server_code("library.root_invalid");
    assert!(matches!(
        RecoveryRouter::route(&err_503_perm, &RecoveryContext::default()),
        RecoverySurface::Banner(b) if b.sphere_mode == SphereMode::Scanning
    ));

    // 409 library.scan_running MUST NOT be misclassified as playlist Conflict.
    assert_eq!(
        RecoveryRouter::classify_http(409, Some("library.scan_running")),
        RecoveryKind::Internal
    );
    assert_eq!(
        RecoveryRouter::classify_http(409, Some("playlists.conflict")),
        RecoveryKind::Conflict
    );
    let err_409_scan = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryRouter::classify_http(409, Some("library.scan_running")),
        "A library scan is already running.",
    )
    .with_http_status(409)
    .with_server_code("library.scan_running");
    match RecoveryRouter::route(&err_409_scan, &RecoveryContext::default()) {
        RecoverySurface::Toast(toast) => {
            assert_ne!(toast.title, "Playlist changed on another device");
        }
        other => panic!("expected Internal toast for 409 scan_running, got {other:?}"),
    }
}

#[test]
fn provider_relink_and_client_drm_never_trigger_timbre_logout() {
    assert_eq!(
        RecoveryRouter::classify_http(401, Some("providers.relink_required")),
        RecoveryKind::ProviderAuthRequired
    );
    assert_eq!(
        RecoveryRouter::classify_http(409, Some("stream.client_drm")),
        RecoveryKind::ClientDrm
    );
    assert_eq!(
        RecoveryRouter::classify_http(409, Some("playlists.federated")),
        RecoveryKind::Conflict
    );

    let relink = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::ProviderAuthRequired,
        "External source account needs to be reconnected.",
    )
    .with_http_status(401)
    .with_server_code("providers.relink_required");
    match RecoveryRouter::route(&relink, &RecoveryContext::default()) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.sphere_mode, SphereMode::Locked);
            assert!(toast.title.contains("reconnect"));
        }
        other => panic!("401 providers.relink_required must route to Toast, got {other:?}"),
    }

    let drm = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::ClientDrm,
        "Track requires client-side DRM decryption.",
    )
    .with_http_status(409)
    .with_server_code("stream.client_drm");
    match RecoveryRouter::route(&drm, &RecoveryContext::default()) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.sphere_mode, SphereMode::Drifting);
            assert!(toast.title.contains("DRM"));
        }
        other => panic!("409 stream.client_drm must route to Toast, got {other:?}"),
    }
}

#[test]
fn provider_feature_501_is_a_toast_not_a_server_outage() {
    assert_eq!(
        RecoveryRouter::classify_http(501, Some("providers.not_supported")),
        RecoveryKind::Internal
    );
    let err = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "Stations are not available for this source.",
    )
    .with_http_status(501)
    .with_server_code("providers.not_supported");
    match RecoveryRouter::route(&err, &RecoveryContext::default()) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.detail, "Stations are not available for this source.");
        }
        other => panic!("expected toast, got {other:?}"),
    }

    let outage = ClientFailure::new(codes::PORT_UNAVAILABLE, RecoveryKind::Internal, "down")
        .with_http_status(501);
    assert!(matches!(
        RecoveryRouter::route(&outage, &RecoveryContext::default()),
        RecoverySurface::FullPage(_)
    ));
}

#[test]
fn plugin_failures_toast_the_real_cause_instead_of_relink_or_outage() {
    for (status, code, title) in [
        (504, "plugin.timeout", "Source timed out"),
        (502, "providers.upstream_error", "Source failed"),
        (503, "plugin.unavailable", "Source failed"),
        (503, "providers.busy", "Source is busy"),
    ] {
        assert_eq!(
            RecoveryRouter::classify_http(status, Some(code)),
            RecoveryKind::Internal,
            "{code}"
        );
        let failure = ClientFailure::new(
            codes::PORT_UNAVAILABLE,
            RecoveryKind::Internal,
            "The source did not answer in time.",
        )
        .with_http_status(status)
        .with_server_code(code);
        match RecoveryRouter::route(&failure, &RecoveryContext::default()) {
            RecoverySurface::Toast(toast) => {
                assert_eq!(toast.title, title);
                assert_eq!(toast.detail, "The source did not answer in time.");
                assert!(toast.actions.contains(&RecoveryAction::CopyLog));
                assert!(toast.actions.contains(&RecoveryAction::SendReport));
                assert!(!toast.actions.contains(&RecoveryAction::OpenSources));
            }
            other => panic!("expected a source toast for {code}, got {other:?}"),
        }
    }
    assert_eq!(
        RecoveryRouter::classify_http(504, None),
        RecoveryKind::ServerUnreachable
    );
}

#[test]
fn server_answers_route_by_code_not_by_status() {
    let failure = |status, code: &str, recovery| {
        ClientFailure::new(codes::PORT_UNAVAILABLE, recovery, "detail")
            .with_http_status(status)
            .with_server_code(code)
    };
    let ctx = RecoveryContext::default();

    let relink = failure(409, "plugin.relink_required", RecoveryKind::Internal);
    match RecoveryRouter::route(&relink, &ctx) {
        RecoverySurface::Toast(toast) => {
            assert!(toast.actions.contains(&RecoveryAction::OpenSources));
        }
        other => panic!("409 plugin.relink_required must offer relink, got {other:?}"),
    }

    let missing = failure(404, "plugin.not_found", RecoveryKind::Internal);
    assert!(matches!(
        RecoveryRouter::route(&missing, &ctx),
        RecoverySurface::FullPage(p) if p.sphere_mode == SphereMode::Drifting
    ));

    for (status, code, title) in [
        (
            503,
            "providers.vault_unavailable",
            "Action could not complete",
        ),
        (504, "fetch.timeout", "Source failed"),
        (502, "fetch.upstream_error", "Source failed"),
        (501, "api.unavailable", "Not available on this server"),
    ] {
        let inline = failure(status, code, RecoveryKind::ServerUnreachable);
        match RecoveryRouter::route(&inline, &ctx) {
            RecoverySurface::Toast(toast) => assert_eq!(toast.title, title, "{code}"),
            other => panic!("{status} {code} must stay inline, got {other:?}"),
        }
    }
}
