//! Auto-hiding right-edge overlay scroll thumb with hover reveal, drag-to-jump,
//! and zero idle frames painted directly inside `SmoothScrollElement`.

use crate::frame_clock::{RepaintSlot, schedule_repaint};
use crate::scale::px;
use crate::smooth_scroll::{ScrollTarget, SmoothScrollState};
use gpui::{
    App, Bounds, Corners, DispatchPhase, EntityId, Hitbox, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Window, fill, hsla, point, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const THUMB_HOLD: Duration = Duration::from_millis(900);
const THUMB_FADE: Duration = Duration::from_millis(240);
const THUMB_INSET_Y_PX: f32 = 6.0;
const THUMB_INSET_RIGHT_PX: f32 = 3.0;
const THUMB_REST_W_PX: f32 = 4.0;
const THUMB_ACTIVE_W_PX: f32 = 6.0;
const THUMB_MIN_H_PX: f32 = 28.0;
const RAIL_HIT_W_PX: f32 = 10.0;

#[derive(Default)]
struct ThumbInner {
    last_offset_y: f32,
    initialized: bool,
    visible: bool,
    last_active: Option<Instant>,
    dragging: bool,
    drag_offset_in_thumb: f32,
    repaint_slot: RepaintSlot,
}

/// Shared overlay scrollbar state embedded inside [`SmoothScrollState`].
#[derive(Clone, Default)]
pub(crate) struct ScrollThumbState {
    inner: Rc<RefCell<ThumbInner>>,
}

/// Compute `(thumb_top_rel_y, thumb_height)` relative to a viewport of height
/// `viewport_h`, returning `None` when the content fits without scrolling.
pub fn thumb_geometry(viewport_h: f32, max_scroll_y: f32, offset_y: f32) -> Option<(f32, f32)> {
    if !viewport_h.is_finite()
        || !max_scroll_y.is_finite()
        || !offset_y.is_finite()
        || max_scroll_y <= 1.0
        || viewport_h <= 24.0
    {
        return None;
    }
    let track_h = (viewport_h - 2.0 * THUMB_INSET_Y_PX).max(THUMB_MIN_H_PX);
    let content_h = viewport_h + max_scroll_y;
    let thumb_h = ((viewport_h / content_h) * track_h).clamp(THUMB_MIN_H_PX, track_h);
    let frac = (-offset_y / max_scroll_y).clamp(0.0, 1.0);
    let top_y = THUMB_INSET_Y_PX + frac * (track_h - thumb_h);
    Some((top_y, thumb_h))
}

fn offset_from_rail_y(
    mouse_y: f32,
    origin_y: f32,
    viewport_h: f32,
    max_scroll_y: f32,
    thumb_h: f32,
    grab_in_thumb: f32,
) -> f32 {
    let track_h = (viewport_h - 2.0 * THUMB_INSET_Y_PX).max(THUMB_MIN_H_PX);
    let travel = (track_h - thumb_h).max(1.0);
    let top_rel = (mouse_y - origin_y - grab_in_thumb - THUMB_INSET_Y_PX).clamp(0.0, travel);
    -((top_rel / travel) * max_scroll_y).clamp(0.0, max_scroll_y)
}

#[expect(
    clippy::too_many_arguments,
    reason = "paints overlay scrollbar and wires pointer drag listeners in one pass"
)]
pub(crate) fn paint_scroll_thumb(
    bounds: Bounds<Pixels>,
    hitbox: &Hitbox,
    target: &ScrollTarget,
    smooth: &SmoothScrollState,
    thumb: &ScrollThumbState,
    reduce_motion: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let viewport_h = crate::scale::design(bounds.size.height);
    let viewport_w = crate::scale::design(bounds.size.width);
    let origin_x = crate::scale::design(bounds.origin.x);
    let origin_y = crate::scale::design(bounds.origin.y);
    let max_y = target.max_scroll_y();
    let offset_y = target.offset_y();

    let Some((thumb_rel_y, thumb_h)) = thumb_geometry(viewport_h, max_y, offset_y) else {
        return;
    };

    let now = Instant::now();
    let mouse = window.mouse_position();
    let mx = crate::scale::design(mouse.x);
    let my = crate::scale::design(mouse.y);
    let right_x = origin_x + viewport_w;
    let rail_hovered = hitbox.should_handle_scroll(window)
        && mx >= right_x - RAIL_HIT_W_PX
        && mx <= right_x
        && my >= origin_y
        && my <= origin_y + viewport_h;

    let (alpha, dragging, next_wake) = {
        let mut s = thumb.inner.borrow_mut();
        let moved = s.initialized && (offset_y - s.last_offset_y).abs() > 0.5;
        s.initialized = true;
        s.last_offset_y = offset_y;
        if moved || s.dragging || (rail_hovered && s.last_active.is_some()) {
            s.last_active = Some(now);
        }
        let (a, wake) = match s.last_active {
            None => (0.0_f32, None),
            Some(_) if s.dragging || rail_hovered => (1.0, None),
            Some(at) => {
                let elapsed = now.saturating_duration_since(at);
                if elapsed < THUMB_HOLD {
                    (1.0, Some((at + THUMB_HOLD, false)))
                } else if !reduce_motion && elapsed < THUMB_HOLD + THUMB_FADE {
                    let frac =
                        elapsed.saturating_sub(THUMB_HOLD).as_secs_f32() / THUMB_FADE.as_secs_f32();
                    ((1.0 - frac).clamp(0.0, 1.0), Some((now, true)))
                } else {
                    s.last_active = None;
                    (0.0, None)
                }
            }
        };
        s.visible = a > 0.01;
        (a, s.dragging, wake)
    };

    if alpha > 0.01 {
        let thumb_w = if dragging || rail_hovered {
            THUMB_ACTIVE_W_PX
        } else {
            THUMB_REST_W_PX
        };
        let thumb_x = right_x - THUMB_INSET_RIGHT_PX - thumb_w;
        let thumb_y = origin_y + thumb_rel_y;
        let base_a = if dragging {
            0.55
        } else if rail_hovered {
            0.44
        } else {
            0.28
        };
        window.paint_quad(
            fill(
                Bounds {
                    origin: point(px(thumb_x), px(thumb_y)),
                    size: size(px(thumb_w), px(thumb_h)),
                },
                hsla(0.0, 0.0, 0.55, base_a * alpha),
            )
            .corner_radii(Corners::all(px(thumb_w * 0.5))),
        );
    }

    if let Some((due, raf)) = next_wake {
        if raf {
            window.request_animation_frame();
        } else {
            let slot = thumb.inner.borrow().repaint_slot.clone();
            schedule_repaint(window, cx, &slot, due);
        }
    }

    register_thumb_drag_listeners(
        window,
        window.current_view(),
        hitbox.clone(),
        target.clone(),
        smooth,
        thumb.clone(),
        bounds,
        thumb_rel_y,
        thumb_h,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "binds overlay scrollbar drag start/move/end without capturing window state"
)]
fn register_thumb_drag_listeners(
    window: &mut Window,
    view_id: EntityId,
    hitbox: Hitbox,
    target: ScrollTarget,
    smooth: &SmoothScrollState,
    thumb: ScrollThumbState,
    bounds: Bounds<Pixels>,
    thumb_rel_y: f32,
    thumb_h: f32,
) {
    let origin_x = crate::scale::design(bounds.origin.x);
    let origin_y = crate::scale::design(bounds.origin.y);
    let viewport_w = crate::scale::design(bounds.size.width);
    let viewport_h = crate::scale::design(bounds.size.height);
    let right_x = origin_x + viewport_w;

    let down_thumb = thumb.clone();
    let down_target = target.clone();
    let down_smooth = smooth.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture
            || event.button != MouseButton::Left
            || !hitbox.should_handle_scroll(window)
            || !down_thumb.inner.borrow().visible
        {
            return;
        }
        let mx = crate::scale::design(event.position.x);
        let my = crate::scale::design(event.position.y);
        if mx < right_x - RAIL_HIT_W_PX
            || mx > right_x
            || my < origin_y
            || my > origin_y + viewport_h
        {
            return;
        }
        let max_y = down_target.max_scroll_y();
        if max_y <= 1.0 {
            return;
        }
        let thumb_top = origin_y + thumb_rel_y;
        let grab = if my >= thumb_top && my <= thumb_top + thumb_h {
            my - thumb_top
        } else {
            thumb_h * 0.5
        };
        down_smooth.cancel();
        let next_y = offset_from_rail_y(my, origin_y, viewport_h, max_y, thumb_h, grab);
        down_target.set_offset_y(next_y);
        {
            let mut s = down_thumb.inner.borrow_mut();
            s.dragging = true;
            s.drag_offset_in_thumb = grab;
            s.last_active = Some(Instant::now());
            s.last_offset_y = next_y;
        }
        cx.stop_propagation();
        cx.notify(view_id);
    });

    let move_thumb = thumb.clone();
    let move_target = target;
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let (dragging, grab) = {
            let s = move_thumb.inner.borrow();
            (s.dragging, s.drag_offset_in_thumb)
        };
        if !dragging {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            move_thumb.inner.borrow_mut().dragging = false;
            cx.notify(view_id);
            return;
        }
        let max_y = move_target.max_scroll_y();
        if max_y > 1.0 {
            let next_y = offset_from_rail_y(
                crate::scale::design(event.position.y),
                origin_y,
                viewport_h,
                max_y,
                thumb_h,
                grab,
            );
            move_target.set_offset_y(next_y);
            let mut s = move_thumb.inner.borrow_mut();
            s.last_offset_y = next_y;
            s.last_active = Some(Instant::now());
            cx.notify(view_id);
        }
    });

    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
            let mut s = thumb.inner.borrow_mut();
            if s.dragging {
                s.dragging = false;
                s.last_active = Some(Instant::now());
                cx.notify(view_id);
            }
        }
    });
}
