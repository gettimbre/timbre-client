//! Regression tests covering Step 2.4 security and UX audit fixes.

use timbre_client_core::RecoveryAction;
use timbre_client_kernel::{
    AuthMode, ClientFailure, FailureCode, RecoveryKind, ServerId, ThemeMode, TrackId,
};
use timbre_ui_gpui::app::art_cache::{THUMB_ART_SIZE_PX, decode_to_render_image};
use timbre_ui_gpui::app::state::{
    AppViewState, ConnectionState, format_album_count, format_album_runtime, format_count,
    format_track_count, join_meta_parts,
};
use timbre_ui_gpui::host::{SavedServer, derive_server_id};

const NET_OFFLINE: FailureCode = FailureCode::new("ui.test_offline_recovery");

fn png_header_only(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(33);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    out.extend_from_slice(&13_u32.to_be_bytes());
    out.extend_from_slice(b"IHDR");
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&[8, 2, 0, 0, 0]);
    out.extend_from_slice(&0_u32.to_be_bytes());
    out
}

#[test]
fn decode_to_render_image_rejects_decompression_bomb_headers() {
    let square_bomb = png_header_only(10_000, 10_000);
    assert!(
        decode_to_render_image(&square_bomb, THUMB_ART_SIZE_PX).is_none(),
        "10000x10000 header must be rejected before decoding"
    );

    let wide_bomb = png_header_only(16_777_216, 1);
    assert!(
        decode_to_render_image(&wide_bomb, THUMB_ART_SIZE_PX).is_none(),
        "16777216x1 header must be rejected before decoding"
    );

    assert!(decode_to_render_image(&[], THUMB_ART_SIZE_PX).is_none());
}

#[test]
fn derive_server_id_distinguishes_scheme_path_and_long_hostnames() {
    let plain_id = derive_server_id("http://music.example.com:4533");
    let tls_id = derive_server_id("https://music.example.com:4533");
    assert_ne!(
        plain_id, tls_id,
        "http and https on the same host:port must produce distinct ServerIds"
    );

    let path_a = derive_server_id("https://music.example.com/library-a");
    let path_b = derive_server_id("https://music.example.com/library-b");
    assert_ne!(
        path_a, path_b,
        "distinct URL paths must produce distinct ServerIds"
    );

    let long_a = derive_server_id(
        "https://very-long-shared-subdomain-prefix-for-timbre-music-01.example.com",
    );
    let long_b = derive_server_id(
        "https://very-long-shared-subdomain-prefix-for-timbre-music-02.example.com",
    );
    assert_ne!(
        long_a, long_b,
        "long hostnames sharing a 44-char prefix must produce distinct ServerIds"
    );

    for id in [&plain_id, &tls_id, &path_a, &path_b, &long_a, &long_b] {
        let s = id.as_str();
        assert!(!s.is_empty() && s.len() <= 64, "invalid id length: {s}");
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'),
            "invalid server id chars: {s}"
        );
    }

    // Trailing slash normalization must keep identical servers deterministic.
    assert_eq!(
        derive_server_id("https://music.example.com/sub/"),
        derive_server_id("HTTPS://MUSIC.EXAMPLE.COM/sub")
    );
}

#[test]
fn apply_failure_uses_recovery_offline_count_and_reset_clears_server_state_and_bumps_epoch() {
    let server_id = ServerId::new("srv-offline-check").expect("valid server id");
    let mut state = AppViewState {
        theme: ThemeMode::Song,
        connection: ConnectionState {
            saved_servers: vec![SavedServer {
                server_id: server_id.clone(),
                name: "Home".to_owned(),
                base_url: "https://home.example.com:4533".to_owned(),
                auth_mode: AuthMode::ApiKey,
                username: Some("alice".to_owned()),
            }],
            recovery_server_id: Some(server_id.clone()),
            recovery_offline_count: 14,
            ..ConnectionState::default()
        },
        ..AppViewState::default()
    };

    let now = std::time::Instant::now();
    let failure = ClientFailure::new(NET_OFFLINE, RecoveryKind::Offline, "Server unreachable");
    state.apply_failure(&failure, "https://home.example.com:4533", now);

    let full = state
        .recovery
        .full_page
        .as_ref()
        .expect("offline failure must populate recovery.full_page");
    assert!(full.actions.contains(&RecoveryAction::PlayOffline {
        downloaded_tracks: 14
    }));

    state
        .catalog
        .offline_track_ids
        .insert(TrackId::new("t1").expect("valid track id"));
    state.search_query = "drift".to_owned();
    state.playback.elapsed_secs = 95;
    let prev_epoch = state.session_epoch;
    state.reset_server_data();

    assert_eq!(state.session_epoch, prev_epoch + 1);
    assert_eq!(state.theme, ThemeMode::Song);
    assert_eq!(state.connection.saved_servers.len(), 1);
    assert!(state.catalog.offline_track_ids.is_empty());
    assert_eq!(state.search_query, "");
    assert_eq!(state.playback.elapsed_secs, 0);
    assert!(state.recovery.full_page.is_none());
    assert!(state.connection.recovery_server_id.is_none());
    assert_eq!(state.connection.recovery_offline_count, 0);
    assert!(state.needs_root_focus);
}

#[test]
fn editorial_album_formatters_handle_singular_runtime_and_empty_parts() {
    assert_eq!(format_count(0), "0");
    assert_eq!(format_count(999), "999");
    assert_eq!(format_count(36_221), "36,221");
    assert_eq!(format_album_count(1), "1 album");
    assert_eq!(format_album_count(4_381), "4,381 albums");
    assert_eq!(format_track_count(0), "0 songs");
    assert_eq!(format_track_count(1), "1 song");
    assert_eq!(format_track_count(12), "12 songs");
    assert_eq!(format_track_count(36_221), "36,221 songs");
    assert_eq!(format_album_runtime(25_000), "< 1 min");
    assert_eq!(format_album_runtime(1_680_000), "28 min");
    assert_eq!(format_album_runtime(7_364_000), "2h 02m");
    assert_eq!(
        join_meta_parts(&["", "2013", " ", "1 song"]),
        "2013  \u{00b7}  1 song"
    );
}

#[test]
fn full_page_failure_closes_expand_and_settings_and_resets_transient_jobs_on_epoch_bump() {
    let mut state = AppViewState {
        expand_open: true,
        settings_open: true,
        ..AppViewState::default()
    };
    state.connection.busy_syncing = true;
    state.connection.busy_scanning = true;
    state.connection.busy_downloading = true;

    let now = std::time::Instant::now();
    let failure = ClientFailure::new(NET_OFFLINE, RecoveryKind::Offline, "Server unreachable");
    state.apply_failure(&failure, "https://home.example.com:4533", now);
    assert!(!state.expand_open, "full-page recovery must close Expand");
    assert!(
        !state.settings_open,
        "full-page recovery must close Settings"
    );
    assert!(state.needs_root_focus);

    state.bump_session_epoch();
    assert!(!state.connection.busy_syncing);
    assert!(!state.connection.busy_scanning);
    assert!(!state.connection.busy_downloading);
}

#[test]
fn text_input_supports_copy_cut_masked_protection_selection_clear_and_cyrillic_shortcuts() {
    use timbre_ui_gpui::app::state::{ShortcutAction, resolve_shortcut};
    use timbre_ui_gpui::app::text_input::{TextInputAction, TextInputState};

    let mut plain = TextInputState::with_value("URL", "https://music.local", false);
    assert_eq!(plain.copy_text().as_deref(), Some("https://music.local"));
    plain.select_all();
    assert!(plain.is_all_selected());
    plain.clear_selection();
    assert!(!plain.is_all_selected());
    plain.set_cursor(5);
    assert_eq!(plain.cursor(), 5);
    assert_eq!(plain.cut_text().as_deref(), Some("https://music.local"));
    assert_eq!(plain.value(), "");

    let mut secret = TextInputState::with_value("Key", "tbk_secret", true);
    assert_eq!(secret.copy_text(), None);
    assert_eq!(secret.cut_text(), None);
    assert_eq!(secret.value(), "tbk_secret");

    // Cyrillic layout physical keys: Ctrl+A (U+0444), Ctrl+V (U+043C), Ctrl+K (U+043B), F (U+0430).
    assert_eq!(
        plain.handle_key("\u{043c}", None, true, Some("pasted")),
        TextInputAction::Changed
    );
    assert_eq!(plain.value(), "pasted");
    assert_eq!(
        plain.handle_key("\u{0444}", None, true, None),
        TextInputAction::None
    );
    assert!(plain.is_all_selected());

    assert_eq!(
        resolve_shortcut("\u{043b}", true, false),
        Some(ShortcutAction::OpenSearch)
    );
    assert_eq!(
        resolve_shortcut("\u{0430}", false, false),
        Some(ShortcutAction::ToggleExpand)
    );
}
