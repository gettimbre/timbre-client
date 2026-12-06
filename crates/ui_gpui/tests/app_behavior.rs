//! Headless behavioral tests for the Round 5 GPUI desktop shell state,
//! dual-pool GPU cover LRU, text input editing, virtualization math,
//! global shortcut routing, and recovery state transitions (zero OS window).

use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use timbre_client_core::RecoveryAction;
use timbre_client_kernel::{
    AlbumId, ClientFailure, FailureCode, InvalidId, PlaybackState, RecoveryKind, ReplayGain,
    SphereMode, TlsMismatch, Track, TrackId,
};
use timbre_ui_gpui::app::art_cache::{
    BoundedLru, HERO_LRU_CAPACITY, MINI_LRU_CAPACITY, THUMB_LRU_CAPACITY,
    decode_square_cover_image, decode_to_render_image,
};
use timbre_ui_gpui::app::state::{
    AppViewState, NavSection, ShortcutAction, format_audio_tag, format_duration_ms,
    format_fingerprint_hex, grid_column_count, grid_row_count, grid_row_slice, resolve_shortcut,
};
use timbre_ui_gpui::app::text_input::{TextInputAction, TextInputState};
use timbre_ui_gpui::host::derive_server_id;

fn sample_track(
    id: &str,
    codec: Option<&str>,
    suffix: &str,
    bit_depth: Option<u8>,
    sample_rate: Option<u32>,
    bitrate_kbps: Option<u32>,
) -> Result<Track, InvalidId> {
    Ok(Track {
        id: TrackId::new(id)?,
        title: "Track".to_owned(),
        sort_name: None,
        album_id: AlbumId::new("alb-1")?,
        album: "Album".to_owned(),
        display_artist: "Artist".to_owned(),
        display_album_artist: "Artist".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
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
        duration_ms: 215_000,
        size: 12_000_000,
        bitrate_kbps,
        sample_rate,
        channels: Some(2),
        bit_depth,
        suffix: suffix.to_owned(),
        container: codec.map(str::to_owned),
        codec: codec.map(str::to_owned),
        validator: None,
        created_at_ms: 0,
    })
}

fn encode_test_png(width: u32, height: u32, rgba: [u8; 4]) -> Result<Vec<u8>, image::ImageError> {
    let img = RgbaImage::from_pixel(width, height, Rgba(rgba));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

#[test]
fn bounded_lru_evicts_least_recently_used_and_returns_replaced_and_drained_values() {
    assert_eq!(MINI_LRU_CAPACITY, 384);
    assert_eq!(THUMB_LRU_CAPACITY, 128);
    assert_eq!(HERO_LRU_CAPACITY, 16);

    let mut lru = BoundedLru::new(3);
    assert_eq!(lru.insert("a", 10u32), Vec::<u32>::new());
    assert_eq!(lru.insert("b", 20u32), Vec::<u32>::new());
    assert_eq!(lru.insert("c", 30u32), Vec::<u32>::new());
    assert_eq!(lru.len(), 3);

    // Promote "a" so "b" becomes least recently used.
    assert_eq!(lru.get(&"a"), Some(&10));
    let evicted = lru.insert("d", 40u32);
    assert_eq!(evicted, vec![20]);
    assert_eq!(lru.peek(&"b"), None);
    assert_eq!(lru.peek(&"a"), Some(&10));

    // Replacing an existing key returns its previous value immediately.
    let replaced = lru.insert("a", 11u32);
    assert_eq!(replaced, vec![10]);
    assert_eq!(lru.len(), 3);

    let mut drained = lru.drain_all();
    drained.sort_unstable();
    assert_eq!(drained, vec![11, 30, 40]);
    assert!(lru.is_empty());
}

#[test]
fn decode_to_render_image_scales_down_valid_png_and_rejects_corrupt_bytes() {
    assert!(decode_to_render_image(&[], 256).is_none());
    assert!(decode_to_render_image(b"not-a-valid-image", 256).is_none());

    let png = encode_test_png(128, 64, [0xAA, 0x55, 0x11, 0xFF]).expect("encode synthetic PNG");
    let img = decode_to_render_image(&png, 64).expect("valid PNG decodes to RenderImage");
    let size = img.size(0);
    assert_eq!(size.width.0, 64);
    assert_eq!(size.height.0, 32);

    let cropped = decode_square_cover_image(&png, 48).expect("rect cover crops to square");
    let cropped_size = cropped.size(0);
    assert_eq!(cropped_size.width.0, 48);
    assert_eq!(cropped_size.height.0, 48);
}

#[test]
fn text_input_supports_utf8_cursor_navigation_select_all_paste_and_masking() {
    let mut input = TextInputState::new("Search", false);
    for (key, ch) in [
        ("k", "\u{041a}"),
        ("i", "\u{0438}"),
        ("n", "\u{043d}"),
        ("o", "\u{043e}"),
    ] {
        assert_eq!(
            input.handle_key(key, Some(ch), false, None),
            TextInputAction::Changed
        );
    }
    assert_eq!(input.value(), "\u{041a}\u{0438}\u{043d}\u{043e}");
    assert_eq!(input.cursor(), 4);

    // Move left twice and insert ASCII mid-word across multibyte boundaries.
    assert_eq!(
        input.handle_key("left", None, false, None),
        TextInputAction::None
    );
    assert_eq!(
        input.handle_key("left", None, false, None),
        TextInputAction::None
    );
    assert_eq!(
        input.handle_key("space", Some(" "), false, None),
        TextInputAction::Changed
    );
    assert_eq!(
        input.display_segments(),
        (
            "\u{041a}\u{0438} ".to_owned(),
            "\u{043d}\u{043e}".to_owned()
        )
    );

    // Backspace deletes space, Delete removes following Cyrillic char.
    assert_eq!(
        input.handle_key("backspace", None, false, None),
        TextInputAction::Changed
    );
    assert_eq!(
        input.handle_key("delete", None, false, None),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "\u{041a}\u{0438}\u{043e}");

    // Ctrl+A followed by Ctrl+V replaces buffer and strips newlines/controls.
    assert_eq!(
        input.handle_key("a", None, true, None),
        TextInputAction::None
    );
    assert!(input.is_all_selected());
    assert_eq!(
        input.handle_key("v", None, true, Some("tbk_secret\r\n123\x07")),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "tbk_secret123");
    assert!(!input.is_all_selected());

    // Masked mode never leaks raw characters in display segments.
    input.set_masked(true);
    input.move_home();
    input.move_right();
    input.move_right();
    let (before, after) = input.display_segments();
    assert_eq!(before.chars().count(), 2);
    assert_eq!(after.chars().count(), 11);
    assert!(before.chars().all(|c| c == '\u{2022}'));
    assert!(after.chars().all(|c| c == '\u{2022}'));
    assert!(!before.contains("tb"));

    assert_eq!(
        input.handle_key("enter", None, false, None),
        TextInputAction::Submit
    );
    assert_eq!(
        input.handle_key("escape", None, false, None),
        TextInputAction::Escape
    );
}

#[test]
fn grid_virtualization_math_partitions_large_catalog_without_gaps_or_overflow() {
    assert_eq!(grid_column_count(f32::NAN), 1);
    assert_eq!(grid_column_count(-200.0), 1);
    assert_eq!(grid_column_count(180.0), 1);
    assert_eq!(grid_column_count(760.0), 4);
    assert_eq!(grid_column_count(5000.0), 12);

    let total_albums = 10_003;
    let cols = grid_column_count(1160.0);
    assert_eq!(cols, 6);
    let rows = grid_row_count(total_albums, cols);
    assert_eq!(rows, 1_668);

    let mut covered = 0usize;
    for row in 0..rows {
        let (start, end) = grid_row_slice(row, cols, total_albums);
        assert_eq!(start, covered);
        assert!(end > start);
        assert!(end - start <= cols);
        covered = end;
    }
    assert_eq!(covered, total_albums);
    assert_eq!(
        grid_row_slice(rows + 5, cols, total_albums),
        (total_albums, total_albums)
    );
}

#[test]
fn global_shortcuts_suppress_single_keys_when_input_focused_but_keep_ctrl_k_and_escape() {
    let cases = [
        ("space", false, false, Some(ShortcutAction::TogglePlay)),
        ("space", false, true, None),
        ("f", false, false, Some(ShortcutAction::ToggleExpand)),
        ("f", false, true, None),
        ("left", false, false, Some(ShortcutAction::SeekBackward)),
        ("right", false, false, Some(ShortcutAction::SeekForward)),
        ("left", false, true, None),
        ("k", true, false, Some(ShortcutAction::OpenSearch)),
        ("k", true, true, Some(ShortcutAction::OpenSearch)),
        ("escape", false, true, Some(ShortcutAction::Escape)),
    ];
    for (key, ctrl, focused, expected) in cases {
        assert_eq!(resolve_shortcut(key, ctrl, focused), expected);
    }
}

#[test]
fn audio_tag_duration_fingerprint_and_server_id_formatters_match_contracts() {
    let flac_hires =
        sample_track("t1", Some("flac"), "flac", Some(24), Some(48_000), None).expect("track");
    assert_eq!(
        format_audio_tag(&flac_hires, false).as_deref(),
        Some("FLAC 24/48")
    );
    assert_eq!(
        format_audio_tag(&flac_hires, true).as_deref(),
        Some("OPUS 160")
    );

    let flac_441 =
        sample_track("t2", Some("flac"), "flac", Some(24), Some(44_100), None).expect("track");
    assert_eq!(
        format_audio_tag(&flac_441, false).as_deref(),
        Some("FLAC 24/44.1")
    );

    let mp3 = sample_track("t3", Some("mp3"), "mp3", None, Some(44_100), Some(320)).expect("track");
    assert_eq!(format_audio_tag(&mp3, false).as_deref(), Some("MP3 320"));

    assert_eq!(format_duration_ms(0), "0:00");
    assert_eq!(format_duration_ms(225_000), "3:45");
    assert_eq!(format_duration_ms(3_909_000), "1:05:09");

    assert_eq!(
        format_fingerprint_hex("a1b2 c3d4-e5f6"),
        "A1:B2:C3:D4:E5:F6"
    );

    let s1 = derive_server_id("https://Music.Local:4533/");
    let s2 = derive_server_id("https://music.local:4533");
    let s3 = derive_server_id("https://music.local:4534");
    assert_eq!(s1, s2);
    assert_ne!(s1, s3);
    assert!(
        s1.as_str()
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    );
}

#[test]
fn recovery_routing_handles_tls_auth_offline_fallback_and_sphere_mode_priorities() {
    let mut state = AppViewState::default();
    state.queue_tracks.push(
        sample_track("t1", Some("flac"), "flac", Some(24), Some(48_000), None).expect("track"),
    );
    state.elapsed_secs = 77;
    state
        .offline_track_ids
        .insert(TrackId::new("t1").expect("valid track id"));
    state
        .offline_track_ids
        .insert(TrackId::new("t2").expect("valid track id"));

    // 1. ServerUnreachable with offline tracks offers PlayOffline { downloaded_tracks: 2 }.
    let unreachable = ClientFailure::new(
        FailureCode::new("ui.test_offline"),
        RecoveryKind::Offline,
        "Cannot reach server.",
    );
    state.apply_failure(&unreachable, "https://nas.local:4533");
    let full = state
        .full_page_recovery
        .as_ref()
        .expect("full-page offline recovery");
    assert_eq!(full.sphere_mode, SphereMode::Offline);
    assert!(full.actions.contains(&RecoveryAction::PlayOffline {
        downloaded_tracks: 2
    }));
    assert_eq!(state.active_sphere_mode(false), SphereMode::Offline);

    // 2. AuthRevoked preserves playback queue and elapsed position while locking sphere.
    state.full_page_recovery = None;
    let revoked = ClientFailure::new(
        FailureCode::new("ui.test_auth"),
        RecoveryKind::AuthRevoked,
        "Device key revoked.",
    );
    state.apply_failure(&revoked, "https://nas.local:4533");
    assert_eq!(state.active_sphere_mode(false), SphereMode::Locked);
    assert_eq!(state.queue_tracks.len(), 1);
    assert_eq!(state.elapsed_secs, 77);

    // 3. StreamFallback routes to floating toast with Try FLAC + Dismiss.
    state.full_page_recovery = None;
    let fallback = ClientFailure::new(
        FailureCode::new("ui.test_fallback"),
        RecoveryKind::StreamFallback,
        "Switched to Opus 160.",
    );
    state.apply_failure(&fallback, "https://nas.local:4533");
    let toast = state
        .toast_recovery
        .as_ref()
        .expect("stream fallback toast");
    assert!(toast.actions.contains(&RecoveryAction::RetryLossless));
    assert!(toast.actions.contains(&RecoveryAction::Dismiss));
    assert_eq!(state.active_sphere_mode(true), SphereMode::Transcoding);

    // 4. TLS certificate rotation opens focused TLS dialog and takes highest priority.
    let tls_err = ClientFailure::new(
        FailureCode::new("ui.test_tls"),
        RecoveryKind::TlsPinMismatch,
        "TLS certificate changed.",
    )
    .with_tls_mismatch(TlsMismatch {
        host_port: "nas.local:4533".to_owned(),
        observed_sha256: "aa".repeat(32),
        previous_sha256: Some("bb".repeat(32)),
    });
    state.apply_failure(&tls_err, "https://nas.local:4533");
    let prompt = state.tls_prompt.as_ref().expect("tls prompt opened");
    assert!(prompt.dialog.is_rotation);
    assert_eq!(state.active_sphere_mode(true), SphereMode::Locked);

    // 5. Operational sphere priority once prompts clear.
    state.tls_prompt = None;
    state.busy_scanning = true;
    assert_eq!(state.active_sphere_mode(true), SphereMode::Scanning);
    state.busy_scanning = false;
    state.busy_syncing = true;
    assert_eq!(state.active_sphere_mode(false), SphereMode::Syncing);
    state.busy_syncing = false;
    state.busy_downloading = true;
    assert_eq!(state.active_sphere_mode(false), SphereMode::Downloading);
    state.busy_downloading = false;
    state.nav = NavSection::Search;
    state.search_query = "kino".to_owned();
    assert_eq!(state.active_sphere_mode(false), SphereMode::Searching);
    state.search_query.clear();
    state.playback_state = PlaybackState::Playing;
    assert_eq!(state.active_sphere_mode(false), SphereMode::Playing);
    state.playback_state = PlaybackState::Paused;
    assert_eq!(state.active_sphere_mode(false), SphereMode::Exploring);
}
