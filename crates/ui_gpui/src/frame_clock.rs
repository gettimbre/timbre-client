//! Timer-paced leaf repaint scheduling so animating leaves wake the root view
//! at their own natural cadence instead of polling every 120-240Hz vsync.

use gpui::{App, Global, Window};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Threshold below which a repaint schedules directly on the next animation frame.
const RAF_THRESHOLD: Duration = Duration::from_millis(4);
/// Shortest gap between continuous repaints while the window is rasterized in
/// software. gpui falls back to WARP when the GPU is gone at startup or after a
/// device loss and never moves back; WARP redraws the whole window on the CPU
/// thread pool, and a 60 Hz loop there kept every core of a 32-thread machine busy.
pub const SOFTWARE_FRAME_INTERVAL: Duration = Duration::from_millis(250);

/// Whether the window currently renders through a software adapter (WARP).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoftwareRender(pub bool);

impl Global for SoftwareRender {}

/// `true` once the renderer probe has seen a software adapter.
pub fn software_render(cx: &App) -> bool {
    cx.try_global::<SoftwareRender>().is_some_and(|g| g.0)
}

/// Earliest instant a continuous animation scheduled for `due` may repaint.
pub fn paced_due(now: Instant, due: Instant, software: bool) -> Instant {
    if software {
        due.max(now + SOFTWARE_FRAME_INTERVAL)
    } else {
        due
    }
}

/// Minimum scrubber repaint interval when playing (falls into direct rAF at
/// native display refresh rate for fast-advancing tracks).
const SCRUBBER_MIN_INTERVAL: Duration = Duration::from_millis(4);
/// Maximum scrubber repaint interval when playing (keeps long tracks responsive).
const SCRUBBER_MAX_INTERVAL: Duration = Duration::from_millis(500);

/// Per-element pending timer guard cleared by the detached wakeup task right
/// before notifying the owning leaf view, so early OS timer wakeups never leave
/// a stale future timestamp blocking subsequent frames.
#[derive(Clone, Default)]
pub(crate) struct RepaintSlot {
    due: Rc<Cell<Option<Instant>>>,
}

/// Schedule a repaint of the currently painting leaf view at `due`.
///
/// Uses `window.request_animation_frame()` when `due` is within 4 ms; otherwise
/// arms a single detached timer tracked by `slot` so duplicate paints never pile
/// up redundant wakeups.
pub(crate) fn schedule_repaint(
    window: &mut Window,
    cx: &mut App,
    slot: &RepaintSlot,
    due: Instant,
) {
    let now = Instant::now();
    let due = paced_due(now, due, software_render(cx));
    let delay = due.saturating_duration_since(now);
    if delay <= RAF_THRESHOLD {
        slot.due.set(None);
        window.request_animation_frame();
        return;
    }
    if slot.due.get().is_some_and(|pending| pending <= due) {
        return;
    }
    slot.due.set(Some(due));
    let slot_ref = slot.clone();
    let view_id = window.current_view();
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(delay).await;
            if slot_ref.due.get() == Some(due) {
                slot_ref.due.set(None);
            }
            let _ = cx.update(|_, cx| cx.notify(view_id));
        })
        .detach();
}

/// Compute the time it takes the scrubber bar to advance by one physical device
/// pixel, clamped into `[4ms, 500ms]` (where `<= 4ms` runs at native display rAF).
pub fn scrubber_repaint_interval(duration_ms: u64, width_px: f32, scale_factor: f32) -> Duration {
    if duration_ms == 0 || !width_px.is_finite() || !scale_factor.is_finite() {
        return SCRUBBER_MAX_INTERVAL;
    }
    let device_px = width_px.max(1.0) * scale_factor.max(1.0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "duration_ms to f64 only computes a clamped millisecond repaint cadence"
    )]
    let raw_ms = (duration_ms as f64 / f64::from(device_px)).floor();
    if !raw_ms.is_finite() || raw_ms <= 0.0 {
        return SCRUBBER_MIN_INTERVAL;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped positive millisecond duration fits inside u64"
    )]
    let clamped_ms = raw_ms.clamp(4.0, 500.0) as u64;
    Duration::from_millis(clamped_ms).clamp(SCRUBBER_MIN_INTERVAL, SCRUBBER_MAX_INTERVAL)
}
