//! Behavioral tests for pure motion curves, entrance specs, sidebar indicator
//! retargeting, route classification, drawer/overlay clocks, and reset.

use std::time::{Duration, Instant};
use timbre_client_core::{RecoveryAction, ToastRecovery};
use timbre_client_kernel::{AlbumId, InvalidId, SphereMode};
use timbre_ui_gpui::app::motion::{
    BACK_CHEVRON, ENTER, GLIDE, INDICATOR_APPEAR, IndicatorFrame, PEER, POP, PUSH,
    SIDEBAR_INDICATOR_HEIGHT_PX, SIDEBAR_INDICATOR_SEED_HEIGHT_PX, TEXT_TAB_UNDERLINE_WIDTH_PX,
    UNDERLINE, indicator_duration, indicator_frame, progress, sidebar_indicator_center_px,
    underline_width, window,
};
use timbre_ui_gpui::app::state::{AppViewState, MotionState, NavTransitionKind, Route};

#[test]
fn cubic_bezier_curves_clamp_endpoints_stay_monotonic_and_handle_bisection() {
    for curve in [ENTER, GLIDE] {
        assert!((curve.sample(0.0) - 0.0).abs() < 1e-6);
        assert!((curve.sample(1.0) - 1.0).abs() < 1e-6);
        assert!((curve.sample(-0.5) - 0.0).abs() < 1e-6);
        assert!((curve.sample(2.0) - 1.0).abs() < 1e-6);
        assert!((curve.sample(f32::NAN) - 0.0).abs() < 1e-6);

        let mut prev = 0.0_f32;
        for step in 0..=1_000_u16 {
            let x = f32::from(step) / 1_000.0;
            let y = curve.sample(x);
            assert!((0.0..=1.0).contains(&y), "sample out of range at {x}: {y}");
            assert!(y + 1e-6 >= prev, "non-monotonic at {x}: {y} < {prev}");
            prev = y;
        }
    }

    let enter_mid = ENTER.sample(0.5);
    assert!(
        (enter_mid - 0.891).abs() < 0.01,
        "expected ENTER(0.5) near 0.891, got {enter_mid}"
    );

    // Near u = 0, ENTER has slope ~0 and must converge cleanly via bisection.
    let tiny = ENTER.sample(1e-4);
    assert!(tiny.is_finite() && tiny > 0.0 && tiny < 0.5);
}

#[test]
fn progress_window_and_enter_spec_frames_enforce_boundaries_and_floor_continuity() {
    assert!((progress(Duration::ZERO, Duration::ZERO) - 1.0).abs() < 1e-6);
    assert!((progress(Duration::from_millis(250), Duration::from_millis(200)) - 1.0).abs() < 1e-6);
    assert!((progress(Duration::from_millis(50), Duration::from_millis(200)) - 0.25).abs() < 1e-6);

    assert!((window(0.2, 0.5, 0.5) - 0.0).abs() < 1e-6);
    assert!((window(0.5, 0.5, 0.5) - 1.0).abs() < 1e-6);
    assert!((window(0.4, 0.6, 0.2) - 1.0).abs() < 1e-6);
    assert!((window(0.1, 0.6, 0.2) - 0.0).abs() < 1e-6);

    let at_zero = PUSH.frame(Duration::ZERO, 0.4).expect("active at t=0");
    assert!((at_zero.opacity - 0.4).abs() < 1e-5);
    assert!((at_zero.dx - 24.0 * 0.6).abs() < 1e-4);
    assert!((at_zero.dy - 0.0).abs() < 1e-5);

    let at_fade_end = PUSH
        .frame(Duration::from_millis(132), 0.0)
        .expect("still moving at fade_end");
    assert!((at_fade_end.opacity - 1.0).abs() < 1e-5);

    let near_end = PUSH
        .frame(PUSH.duration.saturating_sub(Duration::from_millis(1)), 0.0)
        .expect("active 1ms before end");
    assert!(near_end.dx.abs() < 0.5);
    assert!(near_end.dy.abs() < 0.5);

    assert!(PUSH.frame(PUSH.duration, 0.0).is_none());
    assert!(
        PUSH.frame(PUSH.duration + Duration::from_millis(50), 0.0)
            .is_none()
    );

    for floor in [f32::NAN, -1.0, 0.0, 0.5, 2.0] {
        let f = PEER
            .frame(Duration::from_millis(40), floor)
            .expect("active frame");
        assert!(f.opacity.is_finite() && (0.0..=1.0).contains(&f.opacity));
        assert!(f.dx.is_finite() && f.dy.is_finite());
    }

    const {
        assert!(BACK_CHEVRON.duration.as_millis() <= PUSH.duration.as_millis());
        assert!(POP.dx < 0.0);
    }
}

#[test]
fn indicator_duration_frame_and_underline_stay_within_geometry_bounds() {
    assert_eq!(indicator_duration(0), Duration::from_millis(180));
    assert_eq!(indicator_duration(1), Duration::from_millis(180));
    assert_eq!(indicator_duration(2), Duration::from_millis(200));
    assert_eq!(indicator_duration(9), Duration::from_millis(260));

    let center = sidebar_indicator_center_px(2);
    let seed = IndicatorFrame::seed(center);
    for ms in [0, 30, 75, 149] {
        let f = indicator_frame(seed, center, Duration::from_millis(ms), INDICATOR_APPEAR)
            .expect("indicator frame active");
        assert!((f.center - center).abs() < 1e-5);
        assert!(
            (SIDEBAR_INDICATOR_SEED_HEIGHT_PX..=SIDEBAR_INDICATOR_HEIGHT_PX).contains(&f.height)
        );
        assert!((0.0..=1.0).contains(&f.opacity));
    }
    assert!(indicator_frame(seed, center, INDICATOR_APPEAR, INDICATOR_APPEAR).is_none());

    assert!((underline_width(Duration::ZERO) - 6.0).abs() < 1e-5);
    assert!((underline_width(UNDERLINE) - TEXT_TAB_UNDERLINE_WIDTH_PX).abs() < 1e-5);
}

#[test]
fn route_classification_matches_full_transition_table() -> Result<(), InvalidId> {
    let a = AlbumId::new("alb-a")?;
    let b = AlbumId::new("alb-b")?;
    let gallery = Route::Albums { detail: None };
    let detail_a = Route::Albums { detail: Some(a) };
    let detail_b = Route::Albums { detail: Some(b) };

    assert_eq!(
        NavTransitionKind::classify(&gallery, &detail_a),
        Some(NavTransitionKind::Push)
    );
    assert_eq!(
        NavTransitionKind::classify(&detail_a, &gallery),
        Some(NavTransitionKind::Pop)
    );
    assert_eq!(
        NavTransitionKind::classify(&detail_a, &detail_b),
        Some(NavTransitionKind::Push)
    );
    assert_eq!(
        NavTransitionKind::classify(&Route::Search, &detail_a),
        Some(NavTransitionKind::Push)
    );
    assert_eq!(
        NavTransitionKind::classify(&gallery, &Route::Tracks),
        Some(NavTransitionKind::Peer { downward: true })
    );
    assert_eq!(
        NavTransitionKind::classify(&Route::Tracks, &gallery),
        Some(NavTransitionKind::Peer { downward: false })
    );
    assert_eq!(
        NavTransitionKind::classify(&gallery, &Route::Search),
        Some(NavTransitionKind::Peer { downward: true })
    );
    assert_eq!(
        NavTransitionKind::classify(&detail_a, &Route::Tracks),
        Some(NavTransitionKind::Peer { downward: true })
    );
    assert_eq!(NavTransitionKind::classify(&gallery, &gallery), None);
    Ok(())
}

#[test]
fn motion_state_starts_at_rest_and_retargets_rapid_clicks_smoothly() -> Result<(), InvalidId> {
    let t0 = Instant::now();
    let default_motion = MotionState::default();
    assert!(default_motion.stage_frame(t0).is_none());
    assert!(default_motion.detail_frame(t0).is_none());
    assert!(default_motion.back_chevron_frame(t0).is_none());
    assert!(default_motion.indicator_frame_for(0, t0).is_none());
    assert!(default_motion.drawer_open_frame(t0).is_none());
    assert!(default_motion.drawer_tab_frame(t0).is_none());
    assert!(default_motion.expand_cover_frame(t0).is_none());
    assert!(default_motion.settings_frame(t0).is_none());
    assert!(default_motion.toast_frame(t0).is_none());

    let mut state = AppViewState::default();
    let aid = AlbumId::new("alb-1")?;

    // Gallery -> Detail keeps sidebar index 0, so indicator is untouched.
    assert!(state.apply_route(Route::Albums { detail: Some(aid) }, t0));
    assert!(state.motion.indicator_frame_for(0, t0).is_none());
    assert!(state.motion.back_chevron_frame(t0).is_some());

    // Albums -> Search clears indicator; Search -> Albums seeds appear from opacity 0.
    let t1 = t0 + Duration::from_millis(300);
    assert!(state.apply_route(Route::Search, t1));
    assert!(state.motion.indicator_frame_for(0, t1).is_none());
    assert!(state.apply_route(Route::Albums { detail: None }, t1));
    let appeared = state
        .motion
        .indicator_frame_for(0, t1)
        .expect("seeded indicator appear");
    assert!((appeared.opacity - 0.0).abs() < 1e-5);
    assert!((appeared.height - SIDEBAR_INDICATOR_SEED_HEIGHT_PX).abs() < 1e-5);

    // Rapid clicks at 0 / 50 / 100 / 150 ms: non-decreasing stage floor and continuous indicator.
    let base = t1 + Duration::from_millis(400);
    let mut prev_floor = 0.0_f32;
    let hops = [
        (0_u64, Route::Tracks, 1_usize),
        (50, Route::Artists, 2),
        (100, Route::Favorites, 4),
        (150, Route::Playlists, 5),
    ];
    let mut last_idx = 0_usize;
    for (ms, route, next_idx) in hops {
        let now = base + Duration::from_millis(ms);
        let before_center = state
            .motion
            .indicator_frame_for(last_idx, now)
            .map_or_else(|| sidebar_indicator_center_px(last_idx), |f| f.center);
        assert!(state.apply_route(route, now));
        let stage_at_click = state.motion.stage_frame(now).expect("stage active");
        assert!(stage_at_click.opacity + 1e-5 >= prev_floor);
        prev_floor = stage_at_click.opacity;

        let after_center = state
            .motion
            .indicator_frame_for(next_idx, now)
            .expect("indicator retargeted")
            .center;
        assert!(
            (after_center - before_center).abs() < 0.5,
            "indicator jumped from {before_center} to {after_center}"
        );
        last_idx = next_idx;
    }
    Ok(())
}

#[test]
fn drawer_toast_detail_and_server_reset_motion_contracts_hold() {
    let t0 = Instant::now();
    let mut state = AppViewState::default();

    // Drawer: closed -> open -> tab switch -> close.
    state.motion.on_drawer(false, true, None, t0);
    assert!(state.motion.drawer_open_frame(t0).is_some());
    assert!(state.motion.drawer_tab_frame(t0).is_none());

    let t_tab = t0 + Duration::from_millis(300);
    state.motion.on_drawer(true, true, Some(true), t_tab);
    let tab_f = state
        .motion
        .drawer_tab_frame(t_tab)
        .expect("tab frame active");
    assert!(tab_f.dx > 0.0);
    assert!(state.motion.drawer_underline_width(t_tab) < TEXT_TAB_UNDERLINE_WIDTH_PX);

    state.motion.on_drawer(true, false, None, t_tab);
    assert!(state.motion.drawer_open_frame(t_tab).is_none());
    assert!(state.motion.drawer_tab_frame(t_tab).is_none());

    // show_toast twice while already visible never restarts entrance clock.
    let make_toast = |title: &str| ToastRecovery {
        sphere_mode: SphereMode::Transcoding,
        title: title.to_owned(),
        detail: "Detail".to_owned(),
        actions: vec![RecoveryAction::Dismiss],
    };
    state.show_toast(make_toast("First"), t0);
    let t_mid = t0 + Duration::from_millis(80);
    let mid_opacity = state.motion.toast_frame(t_mid).expect("toast mid").opacity;
    state.show_toast(make_toast("Second"), t_mid);
    let after_second = state
        .motion
        .toast_frame(t_mid)
        .expect("toast unchanged")
        .opacity;
    assert!((after_second - mid_opacity).abs() < 1e-5);

    // begin_detail during active stage transition is a no-op; works once settled.
    assert!(state.apply_route(Route::Artists, t0));
    state.motion.begin_detail(t0 + Duration::from_millis(40));
    assert!(
        state
            .motion
            .detail_frame(t0 + Duration::from_millis(40))
            .is_none()
    );
    let settled = t0 + Duration::from_millis(300);
    state.motion.begin_detail(settled);
    assert!(state.motion.detail_frame(settled).is_some());

    // reset_server_data clears all motion clocks.
    state.reset_server_data();
    assert!(state.motion.stage_frame(settled).is_none());
    assert!(state.motion.detail_frame(settled).is_none());
    assert!(state.motion.toast_frame(settled).is_none());
}
