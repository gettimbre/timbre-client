//! Timer-paced leaf repaint scheduling so animating leaves wake the root view
//! at their own natural cadence instead of polling every 120-240Hz vsync.

use gpui::{App, Window};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Threshold below which a repaint schedules directly on the next animation frame.
const RAF_THRESHOLD: Duration = Duration::from_millis(4);
/// Minimum scrubber repaint interval when playing (one 60Hz frame).
const SCRUBBER_MIN_INTERVAL: Duration = Duration::from_millis(16);
/// Maximum scrubber repaint interval when playing (keeps long tracks responsive).
const SCRUBBER_MAX_INTERVAL: Duration = Duration::from_millis(500);
/// Sphere animation frame interval (~30 Hz).
pub const SPHERE_FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// Synced playing lyrics steady-state repaint interval (~60 Hz).
pub const LYRICS_FRAME_INTERVAL: Duration = Duration::from_millis(16);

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
/// pixel, clamped into `[16ms, 500ms]`.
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
    let clamped_ms = raw_ms.clamp(16.0, 500.0) as u64;
    Duration::from_millis(clamped_ms).clamp(SCRUBBER_MIN_INTERVAL, SCRUBBER_MAX_INTERVAL)
}
