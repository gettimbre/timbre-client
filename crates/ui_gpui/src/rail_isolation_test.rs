//! Live GPUI desktop runtime test mounting the real `TimbreApp` view tree to
//! verify that continuous playback leaves and a 500 ms sidebar rail glide never
//! rebuild the cached `SidebarPaneView`, `StagePaneView`, or `DrawerPaneView`
//! panes beyond the single route-change render.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::host::{AppHost, SavedServer};
use crate::scale::px;
use crate::spike_data::sample_enhanced_lyrics;
use crate::test_host::StubHost;
use gpui::{App, AsyncApp, Bounds, WindowBounds, WindowOptions, prelude::*, size};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{AuthMode, PlaybackState, ServerId};

fn open_test_app_window(
    cx: &mut App,
) -> Option<gpui::Task<gpui::Result<gpui::WindowHandle<TimbreApp>>>> {
    let bounds = Bounds::centered(None, size(px(1160.0), px(720.0)), cx);
    let host: Arc<dyn AppHost> = Arc::new(StubHost::new());
    let server_id = ServerId::new("srv-test").ok()?;
    Some(cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        },
        |window, cx| {
            cx.new(|cx| {
                let mut app = TimbreApp::new(host, window, cx);
                app.state.connection.connected_server = Some(SavedServer {
                    server_id,
                    name: "Local".to_owned(),
                    base_url: "https://127.0.0.1:4533".to_owned(),
                    auth_mode: AuthMode::ApiKey,
                    username: Some("tester".to_owned()),
                });
                app.state.playback.playback_state = PlaybackState::Playing;
                app.state.playback.has_lyrics = true;
                let eng = Arc::new(LyricsEngine::new(sample_enhanced_lyrics()));
                app.drawer_lyrics
                    .update(cx, |v, cx| v.set_lyrics(1, eng, cx));
                app.sync_leaf_views(cx);
                app
            })
        },
    ))
}

async fn wait_ms(cx: &AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

#[test]
#[ignore = "opens a real GPUI desktop window; run locally with --ignored"]
fn playback_and_sidebar_rail_glide_do_not_rebuild_cached_panes() {
    let error_slot: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let err_out = Arc::clone(&error_slot);

    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opening = open_test_app_window(cx).expect("valid server id");

        let err_task = Arc::clone(&err_out);
        cx.spawn(async move |cx| {
            let handle = opening.await.expect("open TimbreApp window");
            wait_ms(cx, 350).await;
            let before = handle.update(cx, |app, window, cx| {
                let s = app.sidebar_pane.read(cx).renders.load(Ordering::Acquire);
                let g = app.stage_pane.read(cx).renders.load(Ordering::Acquire);
                let d = app.drawer_pane.read(cx).renders.load(Ordering::Acquire);
                let r = app
                    .sidebar_rail
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                app.navigate(Route::Playlists, Some(window), cx);
                (s, g, d, r)
            });
            wait_ms(cx, 600).await;
            let after = handle.update(cx, |app, _, cx| {
                (
                    app.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
                    app.stage_pane.read(cx).renders.load(Ordering::Acquire),
                    app.drawer_pane.read(cx).renders.load(Ordering::Acquire),
                    app.sidebar_rail
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                    app.hero_flight_view
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                )
            });
            wait_ms(cx, 350).await;
            let settled = handle.update(cx, |app, window, cx| {
                let s2 = app.sidebar_pane.read(cx).renders.load(Ordering::Acquire);
                let g2 = app.stage_pane.read(cx).renders.load(Ordering::Acquire);
                let d2 = app.drawer_pane.read(cx).renders.load(Ordering::Acquire);
                let r2 = app
                    .sidebar_rail
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                let e0 = app
                    .expand_sheet
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                app.toggle_expand(Some(true), window, cx);
                (s2, g2, d2, r2, e0)
            });
            wait_ms(cx, 650).await;
            let after_expand = handle.update(cx, |app, window, cx| {
                let out = (
                    app.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
                    app.stage_pane.read(cx).renders.load(Ordering::Acquire),
                    app.drawer_pane.read(cx).renders.load(Ordering::Acquire),
                    app.expand_sheet
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                    app.state.expand_mounted,
                );
                app.toggle_expand(Some(false), window, cx);
                out
            });
            wait_ms(cx, 650).await;
            let after_close = handle.update(cx, |app, _, _| app.state.expand_mounted);
            let result = match (before, after, settled, after_expand, after_close) {
                (Ok(b), Ok(a), Ok(s), Ok(e), Ok(closed)) => {
                    verify_isolation_counters(b, a, s, e, closed)
                }
                _ => Some("failed reading TimbreApp counters".to_owned()),
            };
            if let Some(msg) = result {
                *err_task.lock().unwrap() = Some(msg);
            }
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    });

    if let Some(err) = error_slot.lock().unwrap().take() {
        panic!("Real TimbreApp rail isolation failed: {err}");
    }
}

fn verify_isolation_counters(
    (s0, g0, d0, r0): (u64, u64, u64, u64),
    (s1, g1, d1, r1, hf1): (u64, u64, u64, u64, u64),
    (s2, g2, d2, r2, e0): (u64, u64, u64, u64, u64),
    (s3, g3, d3, e1, mounted_open): (u64, u64, u64, u64, bool),
    mounted_closed: bool,
) -> Option<String> {
    if r1 <= r0 + 1 {
        Some(format!("rail did not animate: {r0}->{r1}"))
    } else if r2 != r1 {
        Some(format!("rail did not settle after glide: {r1}->{r2}"))
    } else if g1 <= g0 || g2 != g1 {
        Some(format!(
            "stage motion did not animate and settle cleanly: {g0}->{g1}->{g2}"
        ))
    } else if s1 > s0 + 1 || d1 > d0 + 1 || s2 != s1 || d2 != d1 {
        Some(format!(
            "sidebar/drawer rebuilt during stage + rail glide: sb={s0}->{s1}->{s2} dr={d0}->{d1}->{d2}"
        ))
    } else if hf1 != 0 {
        Some(format!("hero flight rendered without album open: {hf1}"))
    } else if !mounted_open || e1 <= e0 + 1 {
        Some(format!(
            "expand sheet did not animate: {e0}->{e1} mounted={mounted_open}"
        ))
    } else if s3 > s2 + 3 || g3 > g2 + 3 || d3 > d2 + 3 {
        Some(format!(
            "workspace panes rebuilt excessively during expand rise: sb={s2}->{s3} st={g2}->{g3} dr={d2}->{d3}"
        ))
    } else if mounted_closed {
        Some("expand sheet failed to unmount after exit".to_owned())
    } else {
        None
    }
}
