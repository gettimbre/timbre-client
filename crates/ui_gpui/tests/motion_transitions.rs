//! Unit contracts for unit-progress transition springs (Expand sheet enter/exit,
//! stage tab/album slides), `MotionSlot` first-render latching and reduced-motion
//! snapping, and cached Search suggested-track regeneration.

use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{AlbumId, ArtId, ReplayGain, Track, TrackId};
use timbre_ui_gpui::app::motion::{
    EXPAND_ENTER_OMEGA, EXPAND_EXIT_OMEGA, MotionSlot, STAGE_ALBUM_OPEN_OMEGA, STAGE_TAB_OMEGA,
    Spring, UNIT_EPS_POS, UNIT_EPS_VEL,
};
use timbre_ui_gpui::app::state::CatalogState;
use timbre_ui_gpui::smooth_scroll::{SmoothScrollState, is_discrete_wheel_lines, step_exp_scroll};

#[test]
fn unit_progress_springs_match_omega_timing_and_retarget_with_omega_continuity() {
    let t0 = Instant::now();
    for (omega, expected_two_pct_ms) in [
        (EXPAND_ENTER_OMEGA, 265_u64),
        (STAGE_ALBUM_OPEN_OMEGA, 243_u64),
        (EXPAND_EXIT_OMEGA, 208_u64),
        (STAGE_TAB_OMEGA, 194_u64),
    ] {
        let mut s = Spring::new_with_params(0.0, t0, omega, UNIT_EPS_POS, UNIT_EPS_VEL);
        assert!(s.retarget(1.0, t0));
        let crossing = (1..=450)
            .find(|&ms| {
                let (x, _) = s.sample(t0 + Duration::from_millis(ms));
                (1.0 - x).abs() <= 0.02
            })
            .expect("2% crossing");
        assert!(
            crossing.abs_diff(expected_two_pct_ms) <= 4,
            "omega={omega}: crossed 2% at {crossing}ms, expected ~{expected_two_pct_ms}ms"
        );
        assert!(s.settled(t0 + Duration::from_millis(550)));
    }

    let mut sheet =
        Spring::new_with_params(0.0, t0, EXPAND_ENTER_OMEGA, UNIT_EPS_POS, UNIT_EPS_VEL);
    assert!(sheet.retarget(1.0, t0));
    let t_mid = t0 + Duration::from_millis(90);
    let (x_before, v_before) = sheet.sample(t_mid);
    assert!(x_before > 0.3 && v_before > 1.0);
    assert!(sheet.retarget_with_omega(0.0, EXPAND_EXIT_OMEGA, t_mid));
    let (x_after, v_after) = sheet.sample(t_mid);
    assert!((x_after - x_before).abs() < 1e-4);
    assert!((v_after - v_before).abs() < 1e-4);
    assert!(sheet.settled(t_mid + Duration::from_millis(550)));
    assert!((sheet.sample(t_mid + Duration::from_millis(550)).0).abs() < 1e-4);
}

#[test]
fn motion_slot_latches_on_first_sample_settles_to_none_and_snaps_on_reduce_motion() {
    let mut slot = MotionSlot::idle();
    assert!(slot.sample(Instant::now()).is_none());

    slot.trigger(16.0, 0.42, STAGE_ALBUM_OPEN_OMEGA, true);
    assert!(!slot.is_active());
    assert!(slot.sample(Instant::now()).is_none());

    slot.trigger(16.0, 0.42, STAGE_ALBUM_OPEN_OMEGA, false);
    assert!(slot.is_active());
    let t_first = Instant::now() + Duration::from_millis(50);
    let (dy0, veil0) = slot.sample(t_first).expect("frame 0 active");
    assert!((dy0 - 16.0).abs() < 1e-4);
    assert!((veil0 - 0.42).abs() < 1e-4);

    let (dy_mid, veil_mid) = slot
        .sample(t_first + Duration::from_millis(80))
        .expect("mid-flight active");
    assert!(dy_mid > 0.0 && dy_mid < dy0);
    assert!(veil_mid > 0.0 && veil_mid < veil0);

    assert!(slot.sample(t_first + Duration::from_millis(600)).is_none());
    assert!(!slot.is_active());
}

#[test]
fn catalog_suggested_tracks_cache_across_renders_and_regenerate_on_refresh() {
    let tracks: Vec<Track> = (0..18_u32)
        .map(|i| Track {
            id: TrackId::new(format!("tr-{i}")).expect("id"),
            title: format!("Song {i}"),
            sort_name: None,
            album_id: AlbumId::new(format!("al-{i}")).expect("id"),
            album: format!("Album {i}"),
            display_artist: format!("Artist {i}"),
            display_album_artist: format!("Artist {i}"),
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
            cover_art_id: Some(ArtId::new(format!("art-{i}")).expect("id")),
            duration_ms: 200_000,
            size: 10_000_000,
            bitrate_kbps: Some(320),
            sample_rate: Some(44_100),
            channels: Some(2),
            bit_depth: Some(16),
            suffix: "flac".to_owned(),
            container: Some("flac".to_owned()),
            codec: Some("flac".to_owned()),
            validator: None,
            created_at_ms: u64::from(i),
        })
        .collect();

    let mut catalog = CatalogState {
        tracks: Arc::from(tracks),
        suggested_seed: 10,
        ..CatalogState::default()
    };
    catalog.ensure_suggested_tracks();
    let initial = catalog.suggested_track_ids.clone();
    assert_eq!(initial.len(), 15);

    // Repeated ensure in the same epoch does not mutate the order.
    catalog.ensure_suggested_tracks();
    assert_eq!(catalog.suggested_track_ids, initial);

    // Explicit refresh advances seed and yields a new ordering.
    catalog.refresh_suggested_tracks();
    assert_eq!(catalog.suggested_track_ids.len(), 15);
    assert_ne!(catalog.suggested_track_ids, initial);
}

#[test]
fn smooth_scroll_is_refresh_rate_independent_reverses_instantly_and_honors_external_resets() {
    // Same elapsed time (120 ms) across 60 Hz, 144 Hz, and 240 Hz reaches the same offset.
    let simulate = |steps: usize| {
        let dt = 0.120_f32 / f32::from(u16::try_from(steps).expect("small"));
        let mut y = 0.0_f32;
        for _ in 0..steps {
            y = step_exp_scroll(y, -300.0, dt);
        }
        y
    };
    let y60 = simulate(7);
    let y144 = simulate(17);
    let y240 = simulate(29);
    assert!((y60 - y240).abs() < 0.05, "60Hz={y60} vs 240Hz={y240}");
    assert!((y144 - y240).abs() < 0.05, "144Hz={y144} vs 240Hz={y240}");

    // Accumulate downward impulse, glide mid-way, then reverse immediately from live offset.
    let t0 = Instant::now();
    let scroll = SmoothScrollState::new();
    assert!(!scroll.apply_wheel_impulse(0.0, 500.0, 108.0, t0)); // clamped at top edge
    assert!(scroll.apply_wheel_impulse(0.0, 500.0, -108.0, t0));
    let (y_mid, more) = scroll
        .step(0.0, 500.0, t0 + Duration::from_millis(40))
        .expect("mid-glide step");
    assert!(more && y_mid < -20.0 && y_mid > -108.0);

    // Opposite impulse reverses cleanly from y_mid toward 0 instead of overshooting downward.
    let t_rev = t0 + Duration::from_millis(45);
    assert!(scroll.apply_wheel_impulse(y_mid, 500.0, 108.0, t_rev));
    let (y_after_rev, _) = scroll
        .step(y_mid, 500.0, t_rev + Duration::from_millis(30))
        .expect("reverse step");
    assert!(y_after_rev > y_mid, "must immediately reverse upward");

    // External programmatic jump cancels remaining inertia immediately.
    assert!(
        scroll
            .step(0.0, 500.0, t_rev + Duration::from_millis(40))
            .is_none()
    );
    assert!(!scroll.is_active());
}

#[test]
fn smooth_scroll_passes_through_fractional_windows_touchpad_deltas() {
    for discrete in [-6.0_f32, -3.0, -1.0, 1.0, 3.0, 6.0] {
        assert!(is_discrete_wheel_lines(discrete), "discrete={discrete}");
    }
    for fractional in [
        0.0_f32,
        0.08,
        -0.25,
        0.5,
        -1.35,
        2.4,
        f32::NAN,
        f32::INFINITY,
    ] {
        assert!(
            !is_discrete_wheel_lines(fractional),
            "fractional={fractional}"
        );
    }

    let t0 = Instant::now();
    let scroll = SmoothScrollState::new();
    // Discrete wheel engages smoothing when idle.
    assert!(scroll.should_smooth_lines(-3.0, t0));
    assert!(scroll.apply_wheel_impulse(0.0, 500.0, -108.0, t0));
    assert!(scroll.is_active());

    // Fractional Windows Precision Touchpad packet cancels wheel inertia and enters pass-through.
    let t_pad = t0 + Duration::from_millis(20);
    assert!(!scroll.should_smooth_lines(-0.25, t_pad));
    assert!(!scroll.is_active());

    // A mid-gesture touchpad packet landing on a whole line stays in native pass-through.
    assert!(!scroll.should_smooth_lines(-1.0, t_pad + Duration::from_millis(16)));

    // After the continuous gesture ends (> 200 ms), discrete mouse wheel smoothing re-engages.
    assert!(scroll.should_smooth_lines(-3.0, t_pad + Duration::from_millis(250)));
}

#[test]
fn overlay_scroll_thumb_hides_when_fit_and_maps_offsets_monotonically() {
    use timbre_ui_gpui::scroll_thumb::thumb_geometry;
    assert_eq!(thumb_geometry(600.0, 0.0, 0.0), None);
    assert_eq!(thumb_geometry(600.0, 0.5, 0.0), None);

    let (top0, h0) = thumb_geometry(600.0, 2_400.0, 0.0).expect("scrollable");
    let (top_mid, h_mid) = thumb_geometry(600.0, 2_400.0, -1_200.0).expect("mid");
    let (top_end, h_end) = thumb_geometry(600.0, 2_400.0, -2_400.0).expect("end");
    assert!((h0 - h_mid).abs() < 1e-4 && (h0 - h_end).abs() < 1e-4);
    assert!(h0 >= 28.0 && top0 < top_mid && top_mid < top_end);
    assert!(top_end + h_end <= 600.0);
}

#[test]
fn extended_shortcuts_support_latin_and_russian_and_respect_input_focus() {
    use timbre_ui_gpui::app::state::{ShortcutAction, resolve_shortcut};
    assert_eq!(
        resolve_shortcut("b", true, false),
        Some(ShortcutAction::ToggleSidebar)
    );
    assert_eq!(
        resolve_shortcut("\u{0438}", true, true),
        Some(ShortcutAction::ToggleSidebar)
    );
    assert_eq!(
        resolve_shortcut(",", true, false),
        Some(ShortcutAction::ToggleSettings)
    );
    assert_eq!(
        resolve_shortcut("left", true, false),
        Some(ShortcutAction::PrevTrack)
    );
    assert_eq!(
        resolve_shortcut("right", true, false),
        Some(ShortcutAction::NextTrack)
    );
    assert_eq!(
        resolve_shortcut("up", true, false),
        Some(ShortcutAction::VolumeUp)
    );
    assert_eq!(
        resolve_shortcut("down", true, false),
        Some(ShortcutAction::VolumeDown)
    );
    assert_eq!(
        resolve_shortcut("m", false, false),
        Some(ShortcutAction::ToggleMute)
    );
    assert_eq!(
        resolve_shortcut("l", false, false),
        Some(ShortcutAction::ToggleLike)
    );
    // Single-key and Ctrl+arrow shortcuts never steal editing keys when an input is focused.
    assert_eq!(resolve_shortcut("m", false, true), None);
    assert_eq!(resolve_shortcut("l", false, true), None);
    assert_eq!(resolve_shortcut("left", true, true), None);
    assert_eq!(resolve_shortcut("right", true, true), None);
}
