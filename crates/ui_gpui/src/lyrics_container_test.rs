//! Wheel scrolling and click-to-seek on lyrics inside the real `TimbreApp`
//! containers (right drawer and Expand), on gpui's headless test platform.
//! That platform draws dirty windows but never runs animation-frame
//! callbacks, so a frame tick notifies the lyrics leaf the way
//! `request_animation_frame` would, and sleeps so the spring sees real time.
#![expect(clippy::expect_used, reason = "fixture setup fails loudly")]

use crate::app::TimbreApp;
use crate::host::{AppHost, SavedServer};
use crate::lyrics_fixtures::{LINE_MS, LINES, lyrics, shelf_lyrics, track};
use crate::lyrics_input::LyricsProbe;
use crate::scale::px;
use crate::test_host::StubHost;
use crate::views::LyricsView;
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, ScrollSource, TestAppContext, TouchPhase, VisualTestContext, point,
};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{AuthMode, LyricsTrack, PlaybackState, ServerId, ThemeMode};

struct Rig {
    app: Entity<TimbreApp>,
    host: Arc<StubHost>,
}

fn rig(cx: &mut TestAppContext) -> (Rig, &mut VisualTestContext) {
    let host = Arc::new(StubHost::new());
    let shared = Arc::clone(&host) as Arc<dyn AppHost>;
    let (app, vcx) = cx.add_window_view(|window, cx| {
        let mut app = TimbreApp::new(shared, window, cx);
        app.state.connection.connected_server = Some(SavedServer {
            server_id: ServerId::new("srv-test").expect("valid id"),
            name: "Local".to_owned(),
            base_url: "https://127.0.0.1:4533".to_owned(),
            auth_mode: AuthMode::ApiKey,
            username: Some("tester".to_owned()),
        });
        app
    });
    (Rig { app, host }, vcx)
}

/// Load lyrics for an active track paused or playing at line 10.
fn load(rig: &Rig, cx: &mut VisualTestContext, synced: bool, state: PlaybackState) {
    load_track(rig, cx, lyrics(synced), state);
}

fn load_track(rig: &Rig, cx: &mut VisualTestContext, lyrics: LyricsTrack, state: PlaybackState) {
    let synced = lyrics.synced;
    rig.host.clock.set_track(LINES * LINE_MS, 48_000);
    rig.host.clock.seek_ms(10 * LINE_MS);
    rig.host.clock.set_state(state);
    let track = track().expect("valid ids");
    cx.update(|_, cx| {
        rig.app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(track, key, 0);
            app.state.playback.playback_state = state;
            app.state.playback.engine_has_track = true;
            app.state.playback.has_lyrics = true;
            app.state.playback.pending_seek = None;
            app.state.playback.pending_resume_ms = None;
            let engine = Arc::new(LyricsEngine::new(lyrics));
            for view in [&app.drawer_lyrics, &app.expand_lyrics] {
                let engine = Arc::clone(&engine);
                view.update(cx, |v, cx| v.set_lyrics(u64::from(synced) + 7, engine, cx));
            }
            app.sync_leaf_views(cx);
            cx.notify();
        });
    });
}

fn frames(rig: &Rig, cx: &mut VisualTestContext, n: u32, view: &Entity<LyricsView>) {
    for _ in 0..n {
        std::thread::sleep(Duration::from_millis(16));
        cx.update(|_, cx| {
            view.update(cx, |_, cx| cx.notify());
            rig.app.update(cx, |app, cx| {
                app.expand_sheet.update(cx, |_, cx| cx.notify());
            });
        });
    }
}

fn center(probe: &LyricsProbe) -> Point<Pixels> {
    let b = probe.bounds.get().expect("lyrics painted");
    point(
        b.origin.x + b.size.width * 0.5,
        b.origin.y + b.size.height * 0.5,
    )
}

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, lines: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, -lines)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
}

fn sought(rig: &Rig, cx: &mut VisualTestContext) -> Option<u64> {
    cx.update(|_, cx| {
        let app = rig.app.read(cx);
        app.state
            .playback
            .pending_seek
            .map(|(ms, _, _)| ms)
            .or(app.state.playback.pending_resume_ms)
    })
}

fn probes(
    rig: &Rig,
    cx: &mut VisualTestContext,
) -> (
    Entity<LyricsView>,
    Rc<LyricsProbe>,
    Entity<LyricsView>,
    Rc<LyricsProbe>,
) {
    cx.update(|_, cx| {
        let app = rig.app.read(cx);
        let (d, e) = (app.drawer_lyrics.clone(), app.expand_lyrics.clone());
        let (dp, ep) = (d.read(cx).probe(), e.read(cx).probe());
        (d, dp, e, ep)
    })
}

fn open_expand(rig: &Rig, cx: &mut VisualTestContext, open: bool) {
    cx.update(|window, cx| {
        rig.app
            .update(cx, |app, cx| app.toggle_expand(Some(open), window, cx));
    });
}

/// Line heights the drawer and Expand leaves are built with in `init_leaves`.
const DRAWER_LINE: f32 = 32.0;
const EXPAND_LINE: f32 = 52.0;

/// Wheel three lines down over the lyrics, let the spring settle, and return
/// how far the painted offset moved. A wheel line scrolls one lyric line.
fn wheel_moves(
    rig: &Rig,
    cx: &mut VisualTestContext,
    view: &Entity<LyricsView>,
    probe: &LyricsProbe,
) -> f32 {
    frames(rig, cx, 30, view);
    let before = probe.scroll_y.get();
    wheel(cx, center(probe), 3.0);
    frames(rig, cx, 120, view);
    probe.scroll_y.get() - before
}

fn assert_three_lines(moved: f32, line: f32, what: &str) {
    assert!(
        (moved - 3.0 * line).abs() < 0.5,
        "{what} moved {moved}px on a 3-line wheel, expected {}px",
        3.0 * line
    );
}

#[gpui::test]
fn wheel_scrolls_plain_lyrics_in_the_drawer_and_expand(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let (drawer, drawer_probe, expand, expand_probe) = probes(&rig, cx);
    load(&rig, cx, false, PlaybackState::Paused);
    let moved = wheel_moves(&rig, cx, &drawer, &drawer_probe);
    assert_three_lines(moved, DRAWER_LINE, "drawer plain lyrics");

    open_expand(&rig, cx, true);
    let moved = wheel_moves(&rig, cx, &expand, &expand_probe);
    assert_three_lines(moved, EXPAND_LINE, "expand plain lyrics");
}

#[gpui::test]
fn wheel_overrides_synced_follow_for_four_seconds(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let (_, _, expand, probe) = probes(&rig, cx);
    // The override window is wall-clock time; snapping keeps a slow runner
    // from spending it on spring frames.
    cx.update(|_, cx| {
        rig.app
            .update(cx, |app, cx| app.action_set_reduce_motion(true, cx));
    });
    open_expand(&rig, cx, true);
    load(&rig, cx, true, PlaybackState::Playing);
    frames(&rig, cx, 3, &expand);
    let following = probe.scroll_y.get();

    wheel(cx, center(&probe), 3.0);
    let wheeled = std::time::Instant::now();
    frames(&rig, cx, 3, &expand);
    let held = probe.scroll_y.get() - following;
    assert!(
        wheeled.elapsed() < Duration::from_millis(3_500),
        "three frames took {:?}, past the override window",
        wheeled.elapsed()
    );
    assert_three_lines(
        held,
        EXPAND_LINE,
        "expand synced lyrics during the override",
    );

    std::thread::sleep(Duration::from_millis(4_500).saturating_sub(wheeled.elapsed()));
    frames(&rig, cx, 3, &expand);
    let back = probe.scroll_y.get();
    assert!(
        (back - following).abs() < 0.5,
        "did not return to the active line: {back} vs {following}"
    );
}

#[gpui::test]
fn clicking_a_synced_line_seeks_playing_and_paused(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let (drawer, drawer_probe, expand, expand_probe) = probes(&rig, cx);
    for state in [PlaybackState::Playing, PlaybackState::Paused] {
        load(&rig, cx, true, state);
        frames(&rig, cx, 40, &drawer);
        let mut at = center(&drawer_probe);
        at.y += px(48.0 * 2.0);
        click(cx, at);
        let seek =
            sought(&rig, cx).unwrap_or_else(|| panic!("drawer click while {state:?} did not seek"));
        assert!(
            seek.is_multiple_of(LINE_MS) && seek > 10 * LINE_MS,
            "drawer click while {state:?} sought {seek}"
        );
    }
    open_expand(&rig, cx, true);
    for state in [PlaybackState::Playing, PlaybackState::Paused] {
        load(&rig, cx, true, state);
        frames(&rig, cx, 40, &expand);
        let mut at = center(&expand_probe);
        at.y += px(48.0 * 2.0);
        click(cx, at);
        let seek =
            sought(&rig, cx).unwrap_or_else(|| panic!("expand click while {state:?} did not seek"));
        assert!(
            seek.is_multiple_of(LINE_MS) && seek > 10 * LINE_MS,
            "expand click while {state:?} sought {seek}"
        );
    }
}

/// Repaint the window from other views only, so the lyrics leaf is drawn
/// from its cached frame, the way scrubber and clock ticks repaint it.
fn repaint_around(rig: &Rig, cx: &mut VisualTestContext, n: u32) {
    for _ in 0..n {
        std::thread::sleep(Duration::from_millis(16));
        cx.update(|_, cx| {
            rig.app.update(cx, |app, cx| {
                app.scrubber.update(cx, |_, cx| cx.notify());
                cx.notify();
            });
        });
    }
}

#[gpui::test]
fn wheel_reaches_lyrics_drawn_from_the_view_cache(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let (drawer, drawer_probe, expand, expand_probe) = probes(&rig, cx);
    load(&rig, cx, false, PlaybackState::Paused);
    frames(&rig, cx, 30, &drawer);
    let paints = drawer_probe.paints.get();
    repaint_around(&rig, cx, 10);
    assert_eq!(
        drawer_probe.paints.get(),
        paints,
        "drawer lyrics were not cached"
    );
    let before = drawer_probe.scroll_y.get();
    wheel(cx, center(&drawer_probe), 3.0);
    frames(&rig, cx, 120, &drawer);
    assert_three_lines(
        drawer_probe.scroll_y.get() - before,
        DRAWER_LINE,
        "cached drawer lyrics",
    );

    open_expand(&rig, cx, true);
    frames(&rig, cx, 30, &expand);
    let paints = expand_probe.paints.get();
    repaint_around(&rig, cx, 10);
    assert_eq!(
        expand_probe.paints.get(),
        paints,
        "expand lyrics were not cached"
    );
    let before = expand_probe.scroll_y.get();
    wheel(cx, center(&expand_probe), 3.0);
    frames(&rig, cx, 120, &expand);
    assert_three_lines(
        expand_probe.scroll_y.get() - before,
        EXPAND_LINE,
        "cached expand lyrics",
    );
}

#[gpui::test]
fn wheel_scrolls_shelf_text_split_by_the_server(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let (drawer, drawer_probe, expand, expand_probe) = probes(&rig, cx);
    let shelf = shelf_lyrics();
    assert_eq!(shelf.lines.len(), 69);
    assert_eq!(shelf.lines.iter().filter(|l| l.text.is_empty()).count(), 13);
    for theme in [ThemeMode::Mono, ThemeMode::Song, ThemeMode::Light] {
        cx.update(|_, cx| {
            rig.app
                .update(cx, |app, cx| app.action_set_theme(theme, cx));
        });
        open_expand(&rig, cx, false);
        load_track(&rig, cx, shelf.clone(), PlaybackState::Playing);
        repaint_around(&rig, cx, 5);
        let moved = wheel_moves(&rig, cx, &drawer, &drawer_probe);
        assert_three_lines(
            moved,
            DRAWER_LINE,
            &format!("{theme:?} drawer shelf lyrics"),
        );
        open_expand(&rig, cx, true);
        load_track(&rig, cx, shelf.clone(), PlaybackState::Playing);
        repaint_around(&rig, cx, 5);
        let moved = wheel_moves(&rig, cx, &expand, &expand_probe);
        assert_three_lines(
            moved,
            EXPAND_LINE,
            &format!("{theme:?} expand shelf lyrics"),
        );
    }
}
