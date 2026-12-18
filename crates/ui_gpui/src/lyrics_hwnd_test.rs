//! Lyrics wheel scrolling on the real Windows platform. The window is never
//! shown; a helper outside the test posts `WM_MOUSEWHEEL` to this process's
//! own window handle, so the event goes through gpui's window procedure.
//! Handshake files live in `TIMBRE_LYRICS_HWND_DIR`: the test writes
//! `request` (pid, client x, client y), the helper answers with `posted`.
#![expect(clippy::expect_used, reason = "fixture setup fails loudly")]

use crate::app::TimbreApp;
use crate::frame_clock::SoftwareRender;
use crate::host::{AppHost, SavedServer};
use crate::lyrics_fixtures::{shelf_lyrics, track};
use crate::lyrics_input::LyricsProbe;
use crate::scale::px;
use crate::test_host::StubHost;
use crate::views::LyricsView;
use gpui::{
    App, AsyncApp, Bounds, Entity, Task, WindowBounds, WindowHandle, WindowOptions, prelude::*,
    size,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{AuthMode, PlaybackState, ServerId};

type Handle = WindowHandle<TimbreApp>;
/// Per scenario: label and (moved px, one notch px) or why it failed.
type Report = Vec<(String, Result<(f32, f32), String>)>;

fn open_hidden(cx: &mut App) -> Task<gpui::Result<Handle>> {
    let bounds = Bounds::centered(None, size(px(1160.0), px(720.0)), cx);
    let host: Arc<dyn AppHost> = Arc::new(StubHost::new());
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            show: false,
            focus: false,
            ..WindowOptions::default()
        },
        |window, cx| {
            cx.new(|cx| {
                let mut app = TimbreApp::new(host, window, cx);
                app.state.connection.connected_server = Some(SavedServer {
                    server_id: ServerId::new("srv-test").expect("valid id"),
                    name: "Local".to_owned(),
                    base_url: "https://127.0.0.1:4533".to_owned(),
                    auth_mode: AuthMode::ApiKey,
                    username: Some("tester".to_owned()),
                });
                app
            })
        },
    )
}

fn load(handle: Handle, cx: &mut AsyncApp) {
    let _ = handle.update(cx, |app, _, cx| {
        let key = app.playback.allocate_track_key();
        app.playback
            .set_active_track(track().expect("valid ids"), key, 0);
        app.state.playback.playback_state = PlaybackState::Paused;
        app.state.playback.engine_has_track = true;
        app.state.playback.has_lyrics = true;
        let engine = Arc::new(LyricsEngine::new(shelf_lyrics()));
        for view in [&app.drawer_lyrics, &app.expand_lyrics] {
            let engine = Arc::clone(&engine);
            view.update(cx, |v, cx| v.set_lyrics(key, engine, cx));
        }
        app.sync_leaf_views(cx);
        cx.notify();
    });
}

async fn draw(handle: Handle, cx: &mut AsyncApp, lyrics: Option<&Entity<LyricsView>>) {
    let _ = handle.update(cx, |app, _, cx| {
        if let Some(view) = lyrics {
            view.update(cx, |_, cx| cx.notify());
        } else {
            app.scrubber.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
    });
    let _ = cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx));
    cx.background_executor()
        .timer(Duration::from_millis(16))
        .await;
}

/// Wheel one notch down through the helper and return how far the lyrics
/// moved and how far one notch should move them (the helper reports the
/// system wheel-lines setting), or why they did not move.
async fn wheel_once(
    handle: Handle,
    cx: &mut AsyncApp,
    dir: &Path,
    view: &Entity<LyricsView>,
    probe: &Rc<LyricsProbe>,
    line_px: f32,
    cached: bool,
) -> Result<(f32, f32), String> {
    let idle = if cached { None } else { Some(view) };
    for _ in 0..30 {
        draw(handle, cx, Some(view)).await;
    }
    for _ in 0..10 {
        draw(handle, cx, None).await;
    }
    let cached_paints = probe.paints.get();
    let b = probe.bounds.get().ok_or("lyrics never painted")?;
    let x = crate::scale::design(b.origin.x + b.size.width * 0.5);
    let y = crate::scale::design(b.origin.y + b.size.height * 0.5);
    let before = probe.scroll_y.get();
    let _ = std::fs::remove_file(dir.join("posted"));
    std::fs::write(
        dir.join("request"),
        format!("{} {x} {y}", std::process::id()),
    )
    .map_err(|e| e.to_string())?;
    let started = Instant::now();
    while !dir.join("posted").exists() {
        if started.elapsed() > Duration::from_secs(20) {
            return Err("helper never posted the wheel".to_owned());
        }
        draw(handle, cx, idle).await;
    }
    let notch_lines: f32 = std::fs::read_to_string(dir.join("posted"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or("helper did not report the wheel-lines setting")?;
    let _ = std::fs::remove_file(dir.join("posted"));
    for _ in 0..20 {
        draw(handle, cx, idle).await;
    }
    if cached && probe.paints.get() == cached_paints {
        return Err("the wheel never reached the cached lyrics leaf".to_owned());
    }
    for _ in 0..120 {
        draw(handle, cx, Some(view)).await;
    }
    Ok((probe.scroll_y.get() - before, notch_lines * line_px))
}

async fn run(handle: Handle, cx: &mut AsyncApp, dir: PathBuf) -> Result<Report, String> {
    let (drawer, expand) = handle
        .update(cx, |app, _, _| {
            (app.drawer_lyrics.clone(), app.expand_lyrics.clone())
        })
        .map_err(|e| e.to_string())?;
    let drawer_probe = drawer.read_with(cx, |v, _| v.probe());
    let expand_probe = expand.read_with(cx, |v, _| v.probe());
    let viewport = handle
        .update(cx, |_, window, _| {
            let before = window.viewport_size();
            window.resize(size(px(1160.0), px(720.0)));
            before
        })
        .map_err(|e| e.to_string())?;
    for _ in 0..5 {
        draw(handle, cx, None).await;
    }
    let after = handle
        .update(cx, |_, window, _| window.viewport_size())
        .map_err(|e| e.to_string())?;
    let mut lines = vec![format!("viewport {viewport:?} -> {after:?}")];
    let mut report = Vec::new();
    for (software, cached) in [(false, false), (false, true), (true, false), (true, true)] {
        cx.update(|cx| cx.set_global(SoftwareRender(software)));
        let label = format!("software={software} cached={cached}");
        let _ = handle.update(cx, |app, window, cx| {
            app.toggle_expand(Some(false), window, cx);
        });
        load(handle, cx);
        let r = wheel_once(handle, cx, &dir, &drawer, &drawer_probe, 32.0, cached).await;
        report.push((format!("{label} drawer"), r));
        let _ = handle.update(cx, |app, window, cx| {
            app.toggle_expand(Some(true), window, cx);
        });
        load(handle, cx);
        let r = wheel_once(handle, cx, &dir, &expand, &expand_probe, 52.0, cached).await;
        report.push((format!("{label} expand"), r));
    }
    for (what, r) in &report {
        lines.push(format!("{what}: {r:?}"));
    }
    if let Ok(log) = crate::lyrics_input::wheel_trace::LOG.lock() {
        lines.extend(log.iter().cloned());
    }
    let _ = std::fs::write(dir.join("report.txt"), lines.join("\n"));
    Ok(report)
}

#[test]
#[ignore = "needs the WM_MOUSEWHEEL helper; run locally with --ignored"]
fn real_wheel_messages_scroll_cached_lyrics() {
    let dir = PathBuf::from(std::env::var("TIMBRE_LYRICS_HWND_DIR").expect("handshake dir"));
    let out: Arc<Mutex<Option<Result<Report, String>>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&out);
    gpui_platform::application().run(move |cx: &mut App| {
        let opening = open_hidden(cx);
        cx.spawn(async move |cx| {
            let handle = opening.await.expect("open hidden window");
            let result = run(handle, cx, dir).await;
            if let Ok(mut s) = slot.lock() {
                *s = Some(result);
            }
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let result = out.lock().ok().and_then(|mut s| s.take());
    let report = match result {
        Some(Ok(report)) => report,
        Some(Err(err)) => panic!("{err}"),
        None => panic!("the app quit before the checks ran"),
    };
    for (what, r) in &report {
        let (moved, want) = r.clone().unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(
            (moved - want).abs() < 0.5,
            "{what} moved {moved}px, want {want}px"
        );
    }
}
