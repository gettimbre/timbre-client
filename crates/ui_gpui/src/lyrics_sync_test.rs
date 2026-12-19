//! Regression tests for unfocused lyrics loading, `Buffering`/`Paused` -> `Playing`
//! wakeup on cached `LyricsView` leaves, and long Wayland paint-gap snapping.
#![expect(clippy::expect_used, reason = "fixture setup fails loudly")]

use crate::app::TimbreApp;
use crate::host::{AppHost, SavedServer};
use crate::lyrics_fixtures::{LINE_MS, LINES, lyrics, track};
use crate::test_host::StubHost;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{AuthMode, PlaybackState, ServerId};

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

#[gpui::test]
fn unfocused_track_change_loads_lyrics_and_wakes_cached_leaf_on_play(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    let tr = track().expect("valid ids");
    rig.host
        .lyrics_by_track
        .lock()
        .expect("lock lyrics")
        .insert(tr.id.clone(), vec![lyrics(true)]);
    rig.host.clock.set_track(LINES * LINE_MS, 48_000);
    rig.host.clock.seek_ms(12 * LINE_MS);
    rig.host.clock.set_state(PlaybackState::Buffering);

    let (drawer, drawer_renders, drawer_probe) = cx.update(|_, cx| {
        let app = rig.app.read(cx);
        let d = app.drawer_lyrics.clone();
        (d.clone(), d.read(cx).render_counter(), d.read(cx).probe())
    });

    // Launch track while buffering and unfocused; lyrics load in background.
    cx.update(|_, cx| {
        rig.app.update(cx, |app, cx| {
            app.start_playback_of_track_mode(tr, 0, false, cx);
        });
    });
    cx.run_until_parked();

    let has_lyrics = cx.update(|_, cx| rig.app.read(cx).state.playback.has_lyrics);
    assert!(
        has_lyrics,
        "track change must load lyrics in the background without window focus"
    );

    // Let intro fade paint out while still Buffering so schedule_next_frame stops.
    std::thread::sleep(Duration::from_millis(220));
    cx.update(|_, cx| {
        drawer.update(cx, |_, cx| cx.notify());
    });
    let renders_before_play = drawer_renders.load(std::sync::atomic::Ordering::Relaxed);
    let paints_before_play = drawer_probe.paints.get();

    // Audio transitions Buffering -> Playing without changing theme/accent/lyrics.
    rig.host.clock.set_state(PlaybackState::Playing);
    cx.update(|_, cx| {
        rig.app.update(cx, |app, cx| {
            app.state.playback.playback_state = PlaybackState::Playing;
            app.sync_leaf_views(cx);
        });
    });
    cx.run_until_parked();

    assert!(
        drawer_renders.load(std::sync::atomic::Ordering::Relaxed) > renders_before_play,
        "transition into Playing must wake the cached LyricsView leaf"
    );
    assert!(
        drawer_probe.paints.get() > paints_before_play,
        "waking LyricsView on Playing must repaint SpringLyricsElement"
    );
}

#[gpui::test]
fn long_paint_gap_snaps_straight_to_background_clock_line(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    rig.host.clock.set_track(LINES * LINE_MS, 48_000);
    rig.host.clock.seek_ms(2 * LINE_MS);
    rig.host.clock.set_state(PlaybackState::Playing);
    let tr = track().expect("valid ids");
    let (drawer, probe) = cx.update(|_, cx| {
        rig.app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(tr, key, 0);
            app.state.playback.playback_state = PlaybackState::Playing;
            app.state.playback.engine_has_track = true;
            app.state.playback.has_lyrics = true;
            let engine = Arc::new(LyricsEngine::new(lyrics(true)));
            app.drawer_lyrics
                .update(cx, |v, cx| v.set_lyrics(key, engine, cx));
            app.sync_leaf_views(cx);
            cx.notify();
            (
                app.drawer_lyrics.clone(),
                app.drawer_lyrics.read(cx).probe(),
            )
        })
    });

    cx.update(|_, cx| drawer.update(cx, |_, cx| cx.notify()));
    let at_line_2 = probe.scroll_y.get();

    // Advance background PlaybackClock while simulating stalled Wayland frames (>600ms).
    rig.host.clock.seek_ms(16 * LINE_MS);
    std::thread::sleep(Duration::from_millis(680));

    // A single frame upon returning to focus/visibility must land right at line 16.
    cx.update(|_, cx| drawer.update(cx, |_, cx| cx.notify()));
    let after_resume = probe.scroll_y.get();
    let expected_jump = f32::from(16u8 - 2) * 32.0;
    assert!(
        (after_resume - (at_line_2 + expected_jump)).abs() < 1.0,
        "single resume frame must snap to line 16 instead of crawling: before={at_line_2}, after={after_resume}, expected_delta={expected_jump}"
    );
}

#[gpui::test]
fn poll_audio_tick_wakes_playing_visible_lyrics_and_idles_when_paused(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx);
    rig.host.clock.set_track(LINES * LINE_MS, 48_000);
    rig.host.clock.seek_ms(5 * LINE_MS);
    rig.host.clock.set_state(PlaybackState::Playing);
    let tr = track().expect("valid ids");
    let drawer_renders = cx.update(|_, cx| {
        rig.app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(tr, key, 0);
            app.state.playback.playback_state = PlaybackState::Playing;
            app.state.playback.engine_has_track = true;
            app.state.playback.has_lyrics = true;
            let engine = Arc::new(LyricsEngine::new(lyrics(true)));
            app.drawer_lyrics
                .update(cx, |v, cx| v.set_lyrics(key, engine, cx));
            app.sync_leaf_views(cx);
            cx.notify();
            app.drawer_lyrics.read(cx).render_counter()
        })
    });

    // While playing and clock advances, poll_audio_tick wakes the visible lyrics leaf.
    let before_playing = drawer_renders.load(std::sync::atomic::Ordering::Relaxed);
    rig.host.clock.advance_samples(48_000);
    cx.update(|_, cx| {
        rig.app.update(cx, TimbreApp::poll_audio_tick);
    });
    cx.run_until_parked();
    assert!(
        drawer_renders.load(std::sync::atomic::Ordering::Relaxed) > before_playing,
        "poll_audio_tick must wake visible lyrics while Playing when clock advances"
    );

    // Once paused with unchanged clock, poll_audio_tick triggers zero extra wakes.
    rig.host.clock.set_state(PlaybackState::Paused);
    cx.update(|_, cx| {
        rig.app.update(cx, TimbreApp::poll_audio_tick);
    });
    cx.run_until_parked();
    let paused_stable = drawer_renders.load(std::sync::atomic::Ordering::Relaxed);
    for _ in 0..5 {
        cx.update(|_, cx| {
            rig.app.update(cx, TimbreApp::poll_audio_tick);
        });
        cx.run_until_parked();
    }
    assert_eq!(
        drawer_renders.load(std::sync::atomic::Ordering::Relaxed),
        paused_stable,
        "paused unchanged clock must trigger zero lyrics wakeups"
    );
}
