//! Headless GPUI tests verifying synced lyrics timing offset calibration:
//! active-line scroll shifting, drawer/Expand leaf mirroring without cached pane
//! rebuilds, and host persistence across track reloads.

use crate::app::TimbreApp;
use crate::host::{AppHost, LyricsHost, SavedServer};
use crate::lyrics_fixtures::{LINE_MS, LINES, lyrics, track};
use crate::test_host::StubHost;
use gpui::{TestAppContext, VisualTestContext};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{AuthMode, PlaybackState, ServerId};

const DRAWER_LINE: f32 = 32.0;

fn pump_frames(app: &gpui::Entity<TimbreApp>, cx: &mut VisualTestContext, n: u32) {
    for _ in 0..n {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.drawer_lyrics.update(cx, |_, cx| cx.notify());
                app.expand_lyrics.update(cx, |_, cx| cx.notify());
            });
        });
    }
}

#[gpui::test]
fn synced_offset_shifts_autoscroll_mirrors_leaves_and_persists_without_pane_rebuilds(
    cx: &mut TestAppContext,
) {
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
        app.action_set_reduce_motion(true, cx);
        app
    });

    // Position playback at line 10 (10 * LINE_MS = 30_000ms; each line is 3_000ms).
    host.clock.set_track(LINES * LINE_MS, 48_000);
    host.clock.seek_ms(10 * LINE_MS);
    host.clock.set_state(PlaybackState::Playing);
    let tr = track().expect("valid ids");
    let tr_id = tr.id.clone();

    let drawer_probe = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(tr, key, 0);
            app.state.playback.playback_state = PlaybackState::Playing;
            app.state.playback.engine_has_track = true;
            app.state.playback.has_lyrics = true;
            let engine = Arc::new(LyricsEngine::new(lyrics(true)));
            app.drawer_lyrics
                .update(cx, |v, cx| v.set_lyrics(key, Arc::clone(&engine), cx));
            app.expand_lyrics
                .update(cx, |v, cx| v.set_lyrics(key, engine, cx));
            app.sync_leaf_views(cx);
            cx.notify();
            app.drawer_lyrics.read(cx).probe()
        })
    });

    pump_frames(&app, vcx, 3);
    let base_scroll = drawer_probe.scroll_y.get();
    let panes_before = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            a.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
            a.stage_pane.read(cx).renders.load(Ordering::Acquire),
            a.drawer_pane.read(cx).renders.load(Ordering::Acquire),
        )
    });

    // Advance lyrics by +3.0s (+1 full line) and verify both leaves mirror it
    // and auto-scroll shifts down by one drawer line without rebuilding cached panes.
    let shift_ms = i32::try_from(LINE_MS).expect("LINE_MS fits i32");
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| app.action_set_lyrics_offset(shift_ms, cx));
    });
    vcx.run_until_parked();
    pump_frames(&app, vcx, 3);

    let shifted_scroll = drawer_probe.scroll_y.get();
    assert!(
        ((shifted_scroll - base_scroll) - DRAWER_LINE).abs() < 0.5,
        "expected +{DRAWER_LINE}px scroll shift, got {base_scroll} -> {shifted_scroll}"
    );

    let (drawer_off, expand_off, panes_after) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            a.drawer_lyrics.read(cx).offset_ms(),
            a.expand_lyrics.read(cx).offset_ms(),
            (
                a.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
                a.stage_pane.read(cx).renders.load(Ordering::Acquire),
                a.drawer_pane.read(cx).renders.load(Ordering::Acquire),
            ),
        )
    });
    assert_eq!(drawer_off, shift_ms);
    assert_eq!(expand_off, shift_ms);
    assert_eq!(
        panes_after, panes_before,
        "adjusting lyrics offset must not rebuild cached workspace panes"
    );
    assert_eq!(
        host.lyrics_offset_ms(&tr_id).expect("read offset"),
        shift_ms
    );

    // Resetting to 0 returns to base scroll and clears persisted storage.
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| app.action_set_lyrics_offset(0, cx));
    });
    vcx.run_until_parked();
    pump_frames(&app, vcx, 3);

    assert!(
        (drawer_probe.scroll_y.get() - base_scroll).abs() < 0.5,
        "reset to 0 must restore base scroll"
    );
    assert_eq!(host.lyrics_offset_ms(&tr_id).expect("read cleared"), 0);
}

#[gpui::test]
fn load_lyrics_restores_persisted_offset_only_for_synced_tracks(cx: &mut TestAppContext) {
    let host = Arc::new(StubHost::new());
    let tr = track().expect("valid ids");
    let tr_id = tr.id.clone();
    host.lyrics_by_track
        .lock()
        .expect("lock lyrics")
        .insert(tr_id.clone(), vec![lyrics(true)]);
    host.set_lyrics_offset_ms(&tr_id, -750)
        .expect("seed saved offset");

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

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(tr.clone(), key, 0);
            app.load_lyrics_for_track(tr_id.clone(), key, cx);
        });
    });
    vcx.run_until_parked();

    let (state_off, drawer_off, expand_off) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            a.state.playback.lyrics_offset_ms,
            a.drawer_lyrics.read(cx).offset_ms(),
            a.expand_lyrics.read(cx).offset_ms(),
        )
    });
    assert_eq!(state_off, -750);
    assert_eq!(drawer_off, -750);
    assert_eq!(expand_off, -750);

    // Reloading plain-only lyrics must keep applied offset at 0.
    host.lyrics_by_track
        .lock()
        .expect("lock lyrics")
        .insert(tr_id.clone(), vec![lyrics(false)]);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let key = app.playback.allocate_track_key();
            app.playback.set_active_track(tr, key, 0);
            app.load_lyrics_for_track(tr_id, key, cx);
        });
    });
    vcx.run_until_parked();

    let (plain_state, plain_drawer, plain_expand) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            a.state.playback.lyrics_offset_ms,
            a.drawer_lyrics.read(cx).offset_ms(),
            a.expand_lyrics.read(cx).offset_ms(),
        )
    });
    assert_eq!(plain_state, 0);
    assert_eq!(plain_drawer, 0);
    assert_eq!(plain_expand, 0);
}
