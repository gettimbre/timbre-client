//! Unit contracts for GPUI-native motion primitives: critically damped rail
//! spring math, mid-flight retarget continuity, cubic lyrics intro easing,
//! ambient snap vs crossfade, timer repaint cadence, 400 ms loading-hint
//! phases, and single-reflow drawer width delta.

use std::time::{Duration, Instant};
use timbre_client_core::{AmbientField, target_palette};
use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};
use timbre_ui_gpui::ambient_element::{
    ambient_next_repaint, should_snap_ambient, step_ambient_field, stops_converged,
};
use timbre_ui_gpui::app::layout::{
    CARD_BORDER_PX, CARD_RIGHT_MARGIN_PX, RIGHT_DRAWER_OUTER_PX, SIDEBAR_WIDTH_PX, cold_card_width,
    shift_stage_width_for_drawer,
};
use timbre_ui_gpui::app::motion::{
    SPRING_EPS_POS, SPRING_EPS_VEL, SPRING_OMEGA, Spring, ease_out_cubic,
    sidebar_indicator_center_px,
};
use timbre_ui_gpui::app::state::{LoadPhase, Selection};
use timbre_ui_gpui::frame_clock::{SOFTWARE_FRAME_INTERVAL, paced_due, scrubber_repaint_interval};

#[test]
fn spring_from_rest_is_monotonic_with_zero_overshoot_and_exact_initial_state() {
    let t0 = Instant::now();
    let mut spring = Spring::new_at(10.0, t0);
    assert!(spring.retarget(118.0, t0));
    let (x0, v0) = spring.sample(t0);
    assert!((x0 - 10.0).abs() < 1e-5);
    assert!(v0.abs() < 1e-5);

    let mut prev_x = x0;
    for ms in 1..=350 {
        let now = t0 + Duration::from_millis(ms);
        let (x, _v) = spring.sample(now);
        assert!(x >= prev_x - 1e-5, "spring moved backward at {ms}ms");
        assert!(x <= 118.0 + 1e-4, "spring overshot target at {ms}ms: {x}");
        prev_x = x;
    }
    assert!(spring.settled(t0 + Duration::from_millis(350)));

    // Downward move (higher row to lower row) is also strictly monotonic.
    let mut down = Spring::new_at(226.0, t0);
    assert!(down.retarget(10.0, t0));
    let mut prev_down = 226.0;
    for ms in 1..=350 {
        let (x, _) = down.sample(t0 + Duration::from_millis(ms));
        assert!(x <= prev_down + 1e-5, "downward spring reversed at {ms}ms");
        assert!(x >= 10.0 - 1e-4, "downward spring overshot at {ms}ms: {x}");
        prev_down = x;
    }
}

#[test]
fn spring_settle_times_and_two_percent_residual_match_analytical_bounds() {
    let t0 = Instant::now();

    // 1-row jump (36px) settles in 225..=245 ms.
    let row0 = sidebar_indicator_center_px(0);
    let row1 = sidebar_indicator_center_px(1);
    assert!((row1 - row0 - 36.0).abs() < 1e-4);
    let mut one_row = Spring::new_at(row0, t0);
    assert!(one_row.retarget(row1, t0));
    let settle_one = (1..=400)
        .find(|&ms| one_row.settled(t0 + Duration::from_millis(ms)))
        .expect("36px spring must settle");
    assert!(
        (225..=245).contains(&settle_one),
        "36px settle {settle_one}ms outside 225..=245ms"
    );
    assert!(!one_row.settled(t0 + Duration::from_millis(settle_one - 16)));
    assert!(one_row.settled(t0 + Duration::from_millis(settle_one)));

    // 2% residual crosses at 194ms +- 3ms (independent of jump amplitude).
    let mut unit = Spring::new_at(0.0, t0);
    assert!(unit.retarget(100.0, t0));
    let two_pct_ms = (1..=300)
        .find(|&ms| {
            let (x, _) = unit.sample(t0 + Duration::from_millis(ms));
            (100.0 - x).abs() <= 2.0
        })
        .expect("2% residual crossing");
    assert!(
        (191..=197).contains(&two_pct_ms),
        "2% residual crossed at {two_pct_ms}ms, expected 194ms +-3ms"
    );

    // Longest jump (6 rows = 216px) settles in 295..=310 ms.
    let row6 = sidebar_indicator_center_px(6);
    assert!((row6 - row0 - 216.0).abs() < 1e-4);
    let mut six_rows = Spring::new_at(row0, t0);
    assert!(six_rows.retarget(row6, t0));
    let settle_six = (1..=400)
        .find(|&ms| six_rows.settled(t0 + Duration::from_millis(ms)))
        .expect("216px spring must settle");
    assert!(
        (295..=310).contains(&settle_six),
        "216px settle {settle_six}ms outside 295..=310ms"
    );
    assert!(!six_rows.settled(t0 + Duration::from_millis(settle_six - 16)));
}

#[test]
fn spring_mid_flight_retarget_preserves_position_and_velocity_and_ignores_same_target() {
    let t0 = Instant::now();
    let mut spring = Spring::new_at(0.0, t0);
    assert!(spring.retarget(180.0, t0));

    let t_mid = t0 + Duration::from_millis(45);
    let (x_before, v_before) = spring.sample(t_mid);
    assert!(v_before.abs() > 100.0, "spring must be moving mid-flight");

    // Retargeting to the same target must be a no-op and not restart the clock.
    assert!(!spring.retarget(180.0, t_mid));
    let (x_same, v_same) = spring.sample(t_mid);
    assert!((x_same - x_before).abs() < 1e-5);
    assert!((v_same - v_before).abs() < 1e-5);

    // Retargeting to a new target preserves exact live position and velocity.
    assert!(spring.retarget(36.0, t_mid));
    let (x_after, v_after) = spring.sample(t_mid);
    assert!(
        (x_after - x_before).abs() < 1e-4,
        "position discontinuity: {x_before} vs {x_after}"
    );
    assert!(
        (v_after - v_before).abs() < 1e-4,
        "velocity discontinuity: {v_before} vs {v_after}"
    );
}

#[test]
fn rapid_retargets_stay_finite_bounded_and_settle_at_final_target() {
    let t0 = Instant::now();
    let targets = [36.0_f32, 216.0, 72.0, 180.0, 108.0];
    let mut spring = Spring::new_at(0.0, t0);
    let mut t = t0;
    let mut prev_x = 0.0_f32;
    let step_ms = 8_u64;
    let step_dt = 0.008_f32;

    for (idx, &target) in targets.iter().enumerate() {
        assert!(spring.retarget(target, t));
        let (x_start, v_start) = spring.sample(t);
        let max_v_bound = v_start.abs() + SPRING_OMEGA * (target - x_start).abs() + 10.0;
        let sub_steps = if idx + 1 == targets.len() { 60 } else { 5 };
        for _ in 0..sub_steps {
            t += Duration::from_millis(step_ms);
            let (x, v) = spring.sample(t);
            assert!(x.is_finite() && v.is_finite(), "non-finite sample");
            let dx = (x - prev_x).abs();
            assert!(
                dx <= max_v_bound * step_dt + 1.0,
                "frame step {dx} exceeded analytic bound {}",
                max_v_bound * step_dt
            );
            prev_x = x;
        }
    }
    assert!(spring.settled(t));
    let (final_x, final_v) = spring.sample(t);
    assert!((final_x - 108.0).abs() <= SPRING_EPS_POS);
    assert!(final_v.abs() <= SPRING_EPS_VEL);
}

#[test]
fn ease_out_cubic_is_exact_monotonic_and_has_no_startup_cusp() {
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert_eq!(ease_out_cubic(-0.5), 0.0);
    assert_eq!(ease_out_cubic(1.5), 1.0);
    assert_eq!(ease_out_cubic(f32::NAN), 0.0);
    assert!(
        ease_out_cubic(0.05) > 0.14,
        "initial slope must stay smooth without cusp: got {}",
        ease_out_cubic(0.05)
    );
    let mut prev = 0.0_f32;
    for i in 1..=100 {
        let t = f32::from(u16::try_from(i).expect("small")) / 100.0;
        let y = ease_out_cubic(t);
        assert!(y >= prev && y <= 1.0);
        prev = y;
    }
}

#[test]
fn ambient_mode_switch_snaps_in_one_render_while_aura_palette_change_crossfades() {
    let warm = SmokedPalette::new(
        Rgb::new(140, 48, 28),
        Rgb::new(38, 52, 92),
        Rgb::new(164, 96, 44),
    );
    let cool = SmokedPalette::new(
        Rgb::new(28, 76, 132),
        Rgb::new(42, 112, 96),
        Rgb::new(72, 128, 168),
    );

    // Mode switches (Mono -> Light -> Song) snap inside `step_ambient_field`
    // in a single render; palette switches inside Song mode crossfade.
    assert!(should_snap_ambient(
        ThemeMode::Mono,
        None,
        ThemeMode::Light,
        None,
        false
    ));
    assert!(!should_snap_ambient(
        ThemeMode::Song,
        Some(warm),
        ThemeMode::Song,
        Some(cool),
        false
    ));
    assert!(should_snap_ambient(
        ThemeMode::Song,
        Some(warm),
        ThemeMode::Song,
        Some(cool),
        true
    ));

    let mut field = AmbientField::new();
    let _ = step_ambient_field(
        &mut field,
        ThemeMode::Mono,
        None,
        ThemeMode::Light,
        None,
        false,
        1.0,
        0.033,
        240,
    );
    assert!(stops_converged(
        field.current_stops(),
        target_palette(ThemeMode::Light, None)
    ));

    let _ = step_ambient_field(
        &mut field,
        ThemeMode::Light,
        None,
        ThemeMode::Song,
        Some(warm),
        false,
        1.0,
        0.033,
        246,
    );
    assert!(stops_converged(
        field.current_stops(),
        target_palette(ThemeMode::Song, Some(warm))
    ));

    // Palette change inside Song mode does NOT converge in one 33ms render.
    let _ = step_ambient_field(
        &mut field,
        ThemeMode::Song,
        Some(warm),
        ThemeMode::Song,
        Some(cool),
        false,
        1.033,
        0.033,
        246,
    );
    assert!(
        !stops_converged(
            field.current_stops(),
            target_palette(ThemeMode::Song, Some(cool))
        ),
        "in-mode Aura palette change must crossfade across multiple frames"
    );

    // With reduced motion (`snap_palette = true`), in-mode palette snaps in one render.
    let _ = step_ambient_field(
        &mut field,
        ThemeMode::Song,
        Some(warm),
        ThemeMode::Song,
        Some(cool),
        true,
        1.066,
        0.033,
        246,
    );
    assert!(stops_converged(
        field.current_stops(),
        target_palette(ThemeMode::Song, Some(cool))
    ));
}

#[test]
fn repaint_cadence_settles_ambient_and_paces_scrubber_to_one_device_pixel() {
    let now = Instant::now();
    assert_eq!(ambient_next_repaint(now, Some(now), false, true), None);
    assert!(ambient_next_repaint(now, Some(now), true, true).is_some());
    assert!(ambient_next_repaint(now, Some(now), false, false).is_some());

    // 240,000 ms across 600 px * 1.5 scale (900 device px) = floor(266.66) = 266 ms.
    assert_eq!(
        scrubber_repaint_interval(240_000, 600.0, 1.5),
        Duration::from_millis(266)
    );
    // Very short track clamps at 4 ms (direct native rAF); very long track clamps at 500 ms.
    assert_eq!(
        scrubber_repaint_interval(2_000, 600.0, 1.0),
        Duration::from_millis(4)
    );
    assert_eq!(
        scrubber_repaint_interval(3_600_000, 600.0, 1.0),
        Duration::from_millis(500)
    );
}

/// Frames a continuous loop gets in `span` when the display offers a vsync
/// every `vsync` and each paint asks for the next one after `ask`.
fn frames_in(span: Duration, vsync: Duration, ask: Duration, software: bool) -> u32 {
    let t0 = Instant::now();
    let mut now = t0;
    let mut next = t0;
    let mut frames = 0;
    while now < t0 + span {
        if now >= next {
            frames += 1;
            next = paced_due(now, now + ask, software);
        }
        now += vsync;
    }
    frames
}

#[test]
fn software_render_caps_vsync_and_timer_loops_at_four_frames_a_second() {
    let ten_s = Duration::from_secs(10);
    let vsync_180hz = Duration::from_micros(5_556);
    // Synced lyrics ask for every vsync, the ambient drift for every 16 ms.
    for ask in [
        Duration::ZERO,
        Duration::from_millis(16),
        Duration::from_millis(33),
    ] {
        let soft = frames_in(ten_s, vsync_180hz, ask, true);
        assert!(
            soft <= 41,
            "{soft} software frames in 10 s for a {ask:?} loop"
        );
    }
    assert!(frames_in(ten_s, vsync_180hz, Duration::ZERO, false) >= 1_790);
    let now = Instant::now();
    let slow = now + Duration::from_secs(2);
    assert_eq!(paced_due(now, slow, true), slow);
    assert_eq!(paced_due(now, now, true), now + SOFTWARE_FRAME_INTERVAL);
}

#[test]
fn selection_phase_follows_400ms_grace_window_and_preserves_ready_on_reselect() {
    let t0 = Instant::now();
    let mut sel: Selection<u32, &'static str> = Selection::default();
    assert_eq!(sel.phase(t0), LoadPhase::Empty);

    sel.request_at(7, t0);
    assert_eq!(sel.phase(t0 + Duration::from_millis(100)), LoadPhase::Grace);
    assert_eq!(sel.phase(t0 + Duration::from_millis(399)), LoadPhase::Grace);
    assert_eq!(sel.phase(t0 + Duration::from_millis(400)), LoadPhase::Slow);

    assert!(sel.resolve(&7, "loaded"));
    assert_eq!(sel.phase(t0 + Duration::from_millis(500)), LoadPhase::Ready);

    // Re-requesting the same already-loaded id stays Ready without blanking.
    sel.request_at(7, t0 + Duration::from_millis(600));
    assert_eq!(sel.phase(t0 + Duration::from_millis(600)), LoadPhase::Ready);
}

#[test]
fn drawer_width_delta_shifts_by_exact_outer_width_and_cold_fallback_subtracts_border() {
    assert_eq!(
        shift_stage_width_for_drawer(Some(1000.0), true),
        Some(692.0)
    );
    assert_eq!(
        shift_stage_width_for_drawer(Some(692.0), false),
        Some(1000.0)
    );
    assert_eq!(shift_stage_width_for_drawer(None, true), None);

    let vp = 1360.0_f32;
    let raw_outer = vp - SIDEBAR_WIDTH_PX - CARD_RIGHT_MARGIN_PX;
    assert_eq!(
        cold_card_width(vp, true, false),
        raw_outer - 2.0 * CARD_BORDER_PX
    );
    assert_eq!(
        cold_card_width(vp, true, true),
        raw_outer - RIGHT_DRAWER_OUTER_PX - 2.0 * CARD_BORDER_PX
    );
}
