//! Live desktop GPUI runtime verification for view caching, theme/palette
//! repainting, paused idle convergence, paused restart, and GPU texture release.

use crate::ambient_element::release_dropped_image_count;
use crate::frame_clock::SoftwareRender;
use crate::scale::px;
use crate::spike::SpikeView;
use gpui::{App, AsyncApp, Bounds, WindowBounds, WindowHandle, WindowOptions, prelude::*, size};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use timbre_client_kernel::{NoopLogger, ThemeMode};

struct RenderCounts {
    amb: u64,
    sph: u64,
    lyr: u64,
    scr: u64,
    top: u64,
    sel: u64,
    trn: u64,
}

fn snapshot_counts(
    handle: WindowHandle<SpikeView>,
    cx: &mut AsyncApp,
) -> Result<RenderCounts, String> {
    handle
        .update(cx, |view, _window, cx| RenderCounts {
            amb: view
                .ambient
                .read(cx)
                .render_counter()
                .load(Ordering::Acquire),
            sph: view
                .brand_sphere
                .read(cx)
                .render_counter()
                .load(Ordering::Acquire),
            lyr: view
                .lyrics
                .read(cx)
                .render_counter()
                .load(Ordering::Acquire),
            scr: view
                .scrubber
                .read(cx)
                .render_counter()
                .load(Ordering::Acquire),
            top: view.top_controls.read(cx).renders.load(Ordering::Acquire),
            sel: view
                .sphere_selector
                .read(cx)
                .renders
                .load(Ordering::Acquire),
            trn: view
                .transport_buttons
                .read(cx)
                .renders
                .load(Ordering::Acquire),
        })
        .map_err(|err| format!("failed reading render counters: {err}"))
}

async fn check_steady_state_caching(
    handle: WindowHandle<SpikeView>,
    cx: &mut AsyncApp,
) -> Result<RenderCounts, String> {
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    let c0 = snapshot_counts(handle, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    let c1 = snapshot_counts(handle, cx)?;
    if c1.amb <= c0.amb + 3 || c1.sph <= c0.sph + 3 || c1.lyr <= c0.lyr + 3 || c1.scr <= c0.scr + 3
    {
        return Err(format!(
            "animating leaf views stalled: amb={} sph={} lyr={} scr={}",
            c1.amb - c0.amb,
            c1.sph - c0.sph,
            c1.lyr - c0.lyr,
            c1.scr - c0.scr
        ));
    }
    if c1.top != c0.top || c1.sel != c0.sel || c1.trn != c0.trn {
        return Err(format!(
            "cached chrome rebuilt during animation: top={}->{} sel={}->{} trn={}->{}",
            c0.top, c1.top, c0.sel, c1.sel, c0.trn, c1.trn
        ));
    }
    Ok(c1)
}

async fn check_software_render_pacing(
    handle: WindowHandle<SpikeView>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    cx.update(|cx| cx.set_global(SoftwareRender(true)));
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    let s0 = snapshot_counts(handle, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(1000))
        .await;
    let s1 = snapshot_counts(handle, cx)?;
    cx.update(|cx| cx.set_global(SoftwareRender(false)));
    // 1000 ms at the 250 ms software pace allows 4 frames; 6 leaves timer jitter.
    let deltas = [
        ("amb", s1.amb - s0.amb),
        ("sph", s1.sph - s0.sph),
        ("lyr", s1.lyr - s0.lyr),
        ("scr", s1.scr - s0.scr),
    ];
    if let Some((leaf, n)) = deltas.iter().find(|(_, n)| *n > 6) {
        return Err(format!(
            "{leaf} repainted {n} times in 1 s under software render"
        ));
    }
    let _ = handle.update(cx, |_, window, _| window.refresh());
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    let h0 = snapshot_counts(handle, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    let h1 = snapshot_counts(handle, cx)?;
    if h1.lyr <= h0.lyr + 6 {
        return Err(format!(
            "lyrics stayed on the software pace after the GPU came back: {}",
            h1.lyr - h0.lyr
        ));
    }
    Ok(())
}

async fn check_theme_and_palette_repaints(
    handle: WindowHandle<SpikeView>,
    before: &RenderCounts,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let _ = handle.update(cx, |view, _window, cx| {
        view.set_theme(ThemeMode::Song, cx);
        view.set_palette(1, cx);
    });
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    let _ = handle.update(cx, |view, _window, cx| {
        view.set_theme(ThemeMode::Light, cx);
    });
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    let after = snapshot_counts(handle, cx)?;
    if after.top <= before.top || after.sel <= before.sel || after.trn <= before.trn {
        return Err(format!(
            "cached chrome stale after theme switch: top={}->{} sel={}->{} trn={}->{}",
            before.top, after.top, before.sel, after.sel, before.trn, after.trn
        ));
    }
    Ok(())
}

async fn check_pause_idle_and_restart(
    handle: WindowHandle<SpikeView>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let _ = handle.update(cx, |view, _window, cx| view.toggle_play(cx));
    cx.background_executor()
        .timer(Duration::from_millis(2500))
        .await;
    let p0 = snapshot_counts(handle, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    let p1 = snapshot_counts(handle, cx)?;
    if p1.amb != p0.amb || p1.sph != p0.sph || p1.lyr != p0.lyr || p1.scr != p0.scr {
        return Err(format!(
            "paused views did not settle to idle: amb={} sph={} lyr={} scr={}",
            p1.amb - p0.amb,
            p1.sph - p0.sph,
            p1.lyr - p0.lyr,
            p1.scr - p0.scr
        ));
    }

    let _ = handle.update(cx, |view, _window, cx| {
        view.clock.seek_ms(12_000);
        view.restart(cx);
    });
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    let after = snapshot_counts(handle, cx)?;
    let pos_ms = handle
        .update(cx, |view, _, _| view.clock.position_ms())
        .map_err(|err| format!("failed reading clock after restart: {err}"))?;
    if pos_ms != 0 || after.lyr <= p1.lyr || after.scr <= p1.scr {
        return Err(format!(
            "paused restart failed: pos_ms={pos_ms} lyr={}->{} scr={}->{}",
            p1.lyr, after.lyr, p1.scr, after.scr
        ));
    }
    Ok(())
}

async fn run_all_runtime_checks(
    handle: WindowHandle<SpikeView>,
    released_before: u64,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let steady = check_steady_state_caching(handle, cx).await?;
    check_software_render_pacing(handle, cx).await?;
    check_theme_and_palette_repaints(handle, &steady, cx).await?;
    check_pause_idle_and_restart(handle, cx).await?;

    let _ = handle.update(cx, |view, _window, cx| view.unmount_ambient(cx));
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    let released_after = release_dropped_image_count();
    if released_after <= released_before {
        return Err(format!(
            "observe_release did not drop ambient RenderImage on unmount: before={released_before} after={released_after}"
        ));
    }
    Ok(())
}

#[test]
#[ignore = "opens a real GPUI desktop window; run locally with --ignored"]
fn spike_runtime_verifies_cached_isolation_theme_repaints_pause_idle_and_gpu_release() {
    let released_before = release_dropped_image_count();
    let error_slot: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let err_out = Arc::clone(&error_slot);

    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(960.0), px(640.0)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            |window, cx| cx.new(|cx| SpikeView::new(Arc::new(NoopLogger), window, cx)),
        );

        let err_task = Arc::clone(&err_out);
        cx.spawn(async move |cx| {
            let handle = opening.await.expect("open real GPUI window");
            if let Err(msg) = run_all_runtime_checks(handle, released_before, cx).await
                && let Ok(mut guard) = err_task.lock()
            {
                *guard = Some(msg);
            }
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    });

    if let Some(err) = error_slot.lock().unwrap().take() {
        panic!("GPUI runtime verification failed: {err}");
    }
    assert!(
        release_dropped_image_count() > released_before,
        "GPU RenderImage release observer must have fired"
    );
}

#[test]
#[ignore = "opens a real GPUI desktop window; run locally with --ignored"]
fn window_close_alone_fires_ambient_observe_release() {
    let released_before = release_dropped_image_count();

    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(800.0), px(500.0)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            |window, cx| cx.new(|cx| SpikeView::new(Arc::new(NoopLogger), window, cx)),
        );

        cx.spawn(async move |cx| {
            let handle = opening.await.expect("open real GPUI window");
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    });

    assert!(
        release_dropped_image_count() > released_before,
        "closing window without unmounting must still fire observe_release and drop RenderImage"
    );
}
