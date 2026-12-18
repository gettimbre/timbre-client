//! Zero-rebuild interactive click-and-drag timeline scrubber reading
//! `Arc<PlaybackClock>`.

use crate::frame_clock::{RepaintSlot, schedule_repaint, scrubber_repaint_interval};
use crate::scale::px;
use crate::theme::tokens_for_with_palette;
use gpui::{
    App, Bounds, Corners, DispatchPhase, Element, ElementId, EntityId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, LayoutId, Length, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Style, Window, fill, point, size,
};
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use timbre_client_kernel::{PlaybackClock, PlaybackState, SmokedPalette, ThemeMode};

const NO_PREVIEW_MS: u64 = u64::MAX;

/// Callback invoked when the user clicks or finishes scrubbing to a timestamp.
pub type SeekCallback = Arc<dyn Fn(u64, &mut App) + Send + Sync>;

struct ScrubDragState {
    dragging: AtomicBool,
    preview_ms: AtomicU64,
}

struct ScrubElementState {
    drag: Arc<ScrubDragState>,
    scheduled: RepaintSlot,
}

impl ScrubElementState {
    fn new() -> Self {
        Self {
            drag: Arc::new(ScrubDragState {
                dragging: AtomicBool::new(false),
                preview_ms: AtomicU64::new(NO_PREVIEW_MS),
            }),
            scheduled: RepaintSlot::default(),
        }
    }
}

/// Horizontal scrubber painted directly via `window.paint_quad` with full
/// click-and-drag scrubbing inside its dedicated leaf view.
pub struct ScrubberElement {
    id: ElementId,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    pending_position_ms: Option<u64>,
    on_seek: Option<SeekCallback>,
}

impl ScrubberElement {
    /// Construct a scrubber bound to `clock`.
    pub fn new(id: impl Into<ElementId>, clock: Arc<PlaybackClock>, theme: ThemeMode) -> Self {
        Self {
            id: id.into(),
            clock,
            theme,
            song_palette: None,
            pending_position_ms: None,
            on_seek: None,
        }
    }

    /// Tint progress fill from the active album palette.
    #[must_use]
    pub fn palette(mut self, song_palette: Option<SmokedPalette>) -> Self {
        self.song_palette = song_palette;
        self
    }

    /// Display an optimistic seek target while an async host seek is settling.
    #[must_use]
    pub fn pending_position_ms(mut self, position_ms: Option<u64>) -> Self {
        self.pending_position_ms = position_ms;
        self
    }

    /// Attach a host seek callback triggered when the user clicks or scrubs.
    #[must_use]
    pub fn on_seek(mut self, callback: SeekCallback) -> Self {
        self.on_seek = Some(callback);
        self
    }
}

impl Element for ScrubberElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = Length::Definite(gpui::relative(1.0));
        style.size.height = Length::Definite(px(16.0).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (drag_state, scheduled_slot) = if let Some(gid) = id {
            window.with_element_state::<ScrubElementState, (Arc<ScrubDragState>, RepaintSlot)>(
                gid,
                |prev, _| {
                    let st = prev.unwrap_or_else(ScrubElementState::new);
                    ((Arc::clone(&st.drag), st.scheduled.clone()), st)
                },
            )
        } else {
            let st = ScrubElementState::new();
            (st.drag, st.scheduled)
        };
        let snap = self.clock.snapshot();
        let is_dragging = drag_state.dragging.load(Ordering::Acquire);
        let preview_ms = drag_state.preview_ms.load(Ordering::Acquire);
        let override_ms = if is_dragging && preview_ms != NO_PREVIEW_MS {
            Some(preview_ms)
        } else {
            self.pending_position_ms
        };
        let progress = compute_progress(override_ms, snap.duration_ms, snap.progress());
        let tokens = tokens_for_with_palette(self.theme, self.song_palette);
        let origin_x = crate::scale::design(bounds.origin.x);
        let width_px = crate::scale::design(bounds.size.width);
        let safe_w = if width_px.is_finite() {
            width_px.max(0.0)
        } else {
            0.0
        };
        let track_h = 4.0_f32;
        let track_y = crate::scale::design(bounds.origin.y)
            + (crate::scale::design(bounds.size.height) - track_h) * 0.5;
        let track_bounds = Bounds {
            origin: point(bounds.origin.x, px(track_y)),
            size: size(bounds.size.width, px(track_h)),
        };
        window.paint_quad(
            fill(track_bounds, tokens.scrubber_track).corner_radii(Corners::all(px(2.0))),
        );
        let fill_w = (safe_w * progress).clamp(0.0, safe_w);
        if fill_w > 0.5 {
            let fill_bounds = Bounds {
                origin: point(bounds.origin.x, px(track_y)),
                size: size(px(fill_w), px(track_h)),
            };
            window.paint_quad(fill(fill_bounds, tokens.accent).corner_radii(Corners::all(px(2.0))));
        }
        if snap.duration_ms > 0 && safe_w > 0.5 {
            let thumb_d = 10.0_f32;
            let max_thumb_x = (origin_x + safe_w - thumb_d).max(origin_x);
            let thumb_x = (origin_x + fill_w - thumb_d * 0.5).clamp(origin_x, max_thumb_x);
            let thumb_bounds = Bounds {
                origin: point(px(thumb_x), px(track_y - (thumb_d - track_h) * 0.5)),
                size: size(px(thumb_d), px(thumb_d)),
            };
            window.paint_quad(
                fill(thumb_bounds, tokens.ink_primary)
                    .corner_radii(Corners::all(px(thumb_d * 0.5))),
            );
        }
        if is_dragging {
            window.request_animation_frame();
        } else if snap.state == PlaybackState::Playing {
            let interval =
                scrubber_repaint_interval(snap.duration_ms, safe_w, window.scale_factor());
            schedule_repaint(window, cx, &scheduled_slot, Instant::now() + interval);
        }
        // Capture owning leaf view during paint; `current_view()` is invalid inside mouse callbacks.
        let view_id = window.current_view();
        register_scrub_listeners(
            window,
            view_id,
            hitbox.clone(),
            &self.clock,
            self.on_seek.clone(),
            drag_state,
            origin_x,
            safe_w,
        );
    }
}

fn compute_progress(override_ms: Option<u64>, duration_ms: u64, clock_progress: f32) -> f32 {
    if let Some(target_ms) = override_ms
        && duration_ms > 0
    {
        #[expect(
            clippy::cast_precision_loss,
            reason = "scrubber ratio is visual pixel progress clamped to 0.0..=1.0"
        )]
        let ratio = target_ms as f32 / duration_ms as f32;
        if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else if clock_progress.is_finite() {
        clock_progress.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "scrubber pointer listeners need owning view id, hitbox, clock, callback, drag state, and geometry"
)]
fn register_scrub_listeners(
    window: &mut Window,
    view_id: EntityId,
    hitbox: Hitbox,
    clock: &Arc<PlaybackClock>,
    on_seek: Option<SeekCallback>,
    drag_state: Arc<ScrubDragState>,
    origin_x: f32,
    width_px: f32,
) {
    let down_clock = Arc::clone(clock);
    let down_drag = Arc::clone(&drag_state);
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }
        let duration_ms = down_clock.snapshot().duration_ms;
        if duration_ms == 0 {
            return;
        }
        let target_ms = seek_ms_from_click(
            origin_x,
            width_px,
            crate::scale::design(event.position.x),
            duration_ms,
        );
        down_drag.preview_ms.store(target_ms, Ordering::Release);
        down_drag.dragging.store(true, Ordering::Release);
        cx.notify(view_id);
    });

    let move_clock = Arc::clone(clock);
    let move_drag = Arc::clone(&drag_state);
    let move_cb = on_seek.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if phase != DispatchPhase::Bubble || !move_drag.dragging.load(Ordering::Acquire) {
            return;
        }
        let duration_ms = move_clock.snapshot().duration_ms;
        if event.pressed_button != Some(MouseButton::Left) {
            move_drag.dragging.store(false, Ordering::Release);
            let target_ms = move_drag.preview_ms.swap(NO_PREVIEW_MS, Ordering::AcqRel);
            if target_ms != NO_PREVIEW_MS && duration_ms > 0 {
                commit_seek(target_ms, &move_clock, move_cb.as_ref(), cx);
            }
            cx.notify(view_id);
            return;
        }
        if duration_ms == 0 {
            move_drag.dragging.store(false, Ordering::Release);
            move_drag.preview_ms.store(NO_PREVIEW_MS, Ordering::Release);
            cx.notify(view_id);
            return;
        }
        let target_ms = seek_ms_from_click(
            origin_x,
            width_px,
            crate::scale::design(event.position.x),
            duration_ms,
        );
        move_drag.preview_ms.store(target_ms, Ordering::Release);
        cx.notify(view_id);
    });

    let up_clock = Arc::clone(clock);
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && drag_state.dragging.swap(false, Ordering::AcqRel)
        {
            drag_state
                .preview_ms
                .store(NO_PREVIEW_MS, Ordering::Release);
            let duration_ms = up_clock.snapshot().duration_ms;
            if duration_ms > 0 {
                let target_ms = seek_ms_from_click(
                    origin_x,
                    width_px,
                    crate::scale::design(event.position.x),
                    duration_ms,
                );
                commit_seek(target_ms, &up_clock, on_seek.as_ref(), cx);
            }
            cx.notify(view_id);
        }
    });
}

fn commit_seek(
    target_ms: u64,
    clock: &Arc<PlaybackClock>,
    on_seek: Option<&SeekCallback>,
    cx: &mut App,
) {
    if let Some(cb) = on_seek {
        cb(target_ms, cx);
    } else {
        // Standalone spike preview has no audio engine callback.
        clock.seek_ms(target_ms);
    }
}

/// Convert a horizontal click or drag coordinate on the scrubber into a
/// clamped millisecond timestamp.
pub fn seek_ms_from_click(left_x: f32, width: f32, click_x: f32, duration_ms: u64) -> u64 {
    if !left_x.is_finite()
        || !width.is_finite()
        || !click_x.is_finite()
        || width <= 0.0
        || duration_ms == 0
    {
        return 0;
    }
    let frac = ((click_x - left_x) / width).clamp(0.0, 1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "scaled fraction is clamped to 0..=1_000_000 before u64 conversion"
    )]
    let micro = (frac * 1_000_000.0).round() as u64;
    let ms = (u128::from(duration_ms) * u128::from(micro)) / 1_000_000;
    u64::try_from(ms).unwrap_or(duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_click_and_drag_coordinates_to_clamped_seek_timestamps() {
        assert_eq!(seek_ms_from_click(100.0, 200.0, 100.0, 40_000), 0);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 200.0, 40_000), 20_000);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 350.0, 40_000), 40_000);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 50.0, 40_000), 0);
        assert_eq!(seek_ms_from_click(100.0, 0.0, 50.0, 40_000), 0);
        assert_eq!(seek_ms_from_click(100.0, f32::NAN, 50.0, 40_000), 0);
        assert_eq!(seek_ms_from_click(100.0, 200.0, f32::NAN, 40_000), 0);
    }
}
