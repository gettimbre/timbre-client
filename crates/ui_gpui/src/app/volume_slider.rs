//! Sleek horizontal continuous volume slider painted with `paint_quad`,
//! supporting zero-rebuild drag previews and NaN/narrow-width guards.

use crate::theme::tokens_for;
use gpui::{
    App, Bounds, Corners, DispatchPhase, Element, ElementId, EntityId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Length, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollDelta, ScrollWheelEvent, Style, Window, fill,
    point, px, size,
};
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use timbre_client_kernel::ThemeMode;

/// Callback invoked during live volume previews or final commit (`0.0..=1.0`).
pub(crate) type VolumeCallback = Arc<dyn Fn(f32, &mut App) + Send + Sync>;

struct VolumeDragState {
    dragging: AtomicBool,
    has_preview: AtomicBool,
    preview_bits: AtomicU32,
}

impl VolumeDragState {
    fn new() -> Self {
        Self {
            dragging: AtomicBool::new(false),
            has_preview: AtomicBool::new(false),
            preview_bits: AtomicU32::new(0),
        }
    }
}

/// Continuous 96px horizontal volume slider matching the transport bar.
pub(crate) struct VolumeSliderElement {
    id: ElementId,
    volume: f32,
    theme: ThemeMode,
    on_preview: VolumeCallback,
    on_commit: VolumeCallback,
}

impl VolumeSliderElement {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        volume: f32,
        theme: ThemeMode,
        on_preview: VolumeCallback,
        on_commit: VolumeCallback,
    ) -> Self {
        Self {
            id: id.into(),
            volume: sanitize_volume(volume),
            theme,
            on_preview,
            on_commit,
        }
    }
}

impl IntoElement for VolumeSliderElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for VolumeSliderElement {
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
        style.size.width = Length::Definite(px(96.0).into());
        style.size.height = Length::Definite(px(18.0).into());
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
        _cx: &mut App,
    ) {
        let drag_state = match id {
            Some(gid) => window.with_element_state::<Arc<VolumeDragState>, Arc<VolumeDragState>>(
                gid,
                |prev, _| {
                    let st = prev.unwrap_or_else(|| Arc::new(VolumeDragState::new()));
                    (Arc::clone(&st), st)
                },
            ),
            None => Arc::new(VolumeDragState::new()),
        };

        let display_vol = if drag_state.has_preview.load(Ordering::Acquire) {
            sanitize_volume(f32::from_bits(
                drag_state.preview_bits.load(Ordering::Acquire),
            ))
        } else {
            self.volume
        };

        let tokens = tokens_for(self.theme);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        let width_px = f32::from(bounds.size.width);
        let height_px = f32::from(bounds.size.height);
        let safe_w = if width_px.is_finite() {
            width_px.max(0.0)
        } else {
            0.0
        };
        let track_h = 4.0_f32;
        let track_y = oy + (height_px - track_h) * 0.5;

        window.paint_quad(
            fill(
                Bounds {
                    origin: point(bounds.origin.x, px(track_y)),
                    size: size(bounds.size.width, px(track_h)),
                },
                tokens.scrubber_track,
            )
            .corner_radii(Corners::all(px(2.0))),
        );

        let fill_w = (safe_w * display_vol).clamp(0.0, safe_w);
        if fill_w > 0.5 {
            window.paint_quad(
                fill(
                    Bounds {
                        origin: point(bounds.origin.x, px(track_y)),
                        size: size(px(fill_w), px(track_h)),
                    },
                    tokens.ink_secondary,
                )
                .corner_radii(Corners::all(px(2.0))),
            );
        }

        if safe_w > 0.5 {
            let thumb_d = 8.0_f32;
            let thumb_x = volume_thumb_x(ox, safe_w, display_vol);
            window.paint_quad(
                fill(
                    Bounds {
                        origin: point(px(thumb_x), px(track_y - (thumb_d - track_h) * 0.5)),
                        size: size(px(thumb_d), px(thumb_d)),
                    },
                    tokens.ink_primary,
                )
                .corner_radii(Corners::all(px(thumb_d * 0.5))),
            );
        }

        // Capture the owning leaf view during paint so pointer events notify it
        // directly instead of calling `window.request_animation_frame()` outside paint.
        let view_id = window.current_view();
        register_volume_listeners(
            window,
            view_id,
            hitbox.clone(),
            drag_state,
            Arc::clone(&self.on_preview),
            Arc::clone(&self.on_commit),
            ox,
            safe_w,
            display_vol,
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "volume pointer listeners need owning view id, hitbox, drag state, callbacks, geometry, and live volume"
)]
fn register_volume_listeners(
    window: &mut Window,
    view_id: EntityId,
    hitbox: Hitbox,
    drag_state: Arc<VolumeDragState>,
    on_preview: VolumeCallback,
    on_commit: VolumeCallback,
    origin_x: f32,
    width_px: f32,
    display_vol: f32,
) {
    let wheel_hitbox = hitbox.clone();
    let down_state = Arc::clone(&drag_state);
    let down_preview = Arc::clone(&on_preview);
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }
        let next = volume_from_x(origin_x, width_px, f32::from(event.position.x));
        down_state
            .preview_bits
            .store(next.to_bits(), Ordering::Release);
        down_state.has_preview.store(true, Ordering::Release);
        down_state.dragging.store(true, Ordering::Release);
        down_preview(next, cx);
        cx.notify(view_id);
    });

    let move_state = Arc::clone(&drag_state);
    let move_commit = Arc::clone(&on_commit);
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if phase != DispatchPhase::Bubble || !move_state.dragging.load(Ordering::Acquire) {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            move_state.dragging.store(false, Ordering::Release);
            let final_vol = if move_state.has_preview.swap(false, Ordering::AcqRel) {
                sanitize_volume(f32::from_bits(
                    move_state.preview_bits.load(Ordering::Acquire),
                ))
            } else {
                volume_from_x(origin_x, width_px, f32::from(event.position.x))
            };
            move_commit(final_vol, cx);
            cx.notify(view_id);
            return;
        }
        let next = volume_from_x(origin_x, width_px, f32::from(event.position.x));
        move_state
            .preview_bits
            .store(next.to_bits(), Ordering::Release);
        move_state.has_preview.store(true, Ordering::Release);
        on_preview(next, cx);
        cx.notify(view_id);
    });

    let wheel_commit = Arc::clone(&on_commit);
    let wheel_vol = display_vol;
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !wheel_hitbox.is_hovered(window) {
            return;
        }
        let step = volume_wheel_step(event.delta);
        if step.abs() < 0.0005 {
            return;
        }
        let next = (wheel_vol + step).clamp(0.0, 1.0);
        wheel_commit(next, cx);
        cx.stop_propagation();
        cx.notify(view_id);
    });

    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && drag_state.dragging.swap(false, Ordering::AcqRel)
        {
            drag_state.has_preview.store(false, Ordering::Release);
            let next = volume_from_x(origin_x, width_px, f32::from(event.position.x));
            on_commit(next, cx);
            cx.notify(view_id);
        }
    });
}

/// Sanitize a floating-point volume ratio into finite `[0.0, 1.0]`.
pub(crate) fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Compute a safely clamped horizontal thumb origin x inside `[origin_x, max]`.
pub(crate) fn volume_thumb_x(origin_x: f32, width_px: f32, volume: f32) -> f32 {
    let safe_ox = if origin_x.is_finite() { origin_x } else { 0.0 };
    let safe_w = if width_px.is_finite() {
        width_px.max(0.0)
    } else {
        0.0
    };
    let fill_w = (safe_w * sanitize_volume(volume)).clamp(0.0, safe_w);
    let max_x = (safe_ox + safe_w - 8.0).max(safe_ox);
    (safe_ox + fill_w - 4.0).clamp(safe_ox, max_x)
}

/// Convert a horizontal pointer coordinate on `[left_x, left_x + width]` into `[0.0, 1.0]`.
pub(crate) fn volume_from_x(left_x: f32, width: f32, click_x: f32) -> f32 {
    if !left_x.is_finite() || !width.is_finite() || !click_x.is_finite() || width <= 0.0 {
        return 0.0;
    }
    ((click_x - left_x) / width).clamp(0.0, 1.0)
}

/// Convert a scroll-wheel or touchpad delta into a clamped volume delta.
/// Mouse-wheel detents (`Lines`) step 5% per notch; touchpad `Pixels` scale proportionally.
pub(crate) fn volume_wheel_step(delta: ScrollDelta) -> f32 {
    let raw = match delta {
        ScrollDelta::Lines(lines) => {
            if lines.y.is_finite() && lines.y.abs() >= 0.01 {
                lines.y.signum() * 0.05
            } else {
                0.0
            }
        }
        ScrollDelta::Pixels(pixels) => {
            let dy = f32::from(pixels.y);
            if dy.is_finite() {
                (dy / 48.0) * 0.05
            } else {
                0.0
            }
        }
    };
    raw.clamp(-0.10, 0.10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_non_finite_values_and_narrow_slider_widths_without_panicking() {
        assert!((sanitize_volume(f32::NAN) - 0.0).abs() < f32::EPSILON);
        assert!((sanitize_volume(f32::INFINITY) - 0.0).abs() < f32::EPSILON);
        assert!((sanitize_volume(-0.5) - 0.0).abs() < f32::EPSILON);
        assert!((sanitize_volume(2.5) - 1.0).abs() < f32::EPSILON);

        for width in [0.0, 0.5, 1.0, 2.9, -4.0, f32::NAN, 76.0] {
            let x = volume_thumb_x(100.0, width, 0.8);
            assert!(x.is_finite());
            assert!(x >= 100.0);
        }

        assert!((volume_from_x(10.0, 0.0, 20.0) - 0.0).abs() < f32::EPSILON);
        assert!((volume_from_x(10.0, f32::NAN, 20.0) - 0.0).abs() < f32::EPSILON);
        assert!((volume_from_x(10.0, 100.0, f32::NAN) - 0.0).abs() < f32::EPSILON);
        assert!((volume_from_x(10.0, 100.0, 60.0) - 0.5).abs() < 1e-6);

        assert!((volume_wheel_step(ScrollDelta::Lines(point(0.0, 3.0))) - 0.05).abs() < 1e-6);
        assert!((volume_wheel_step(ScrollDelta::Lines(point(0.0, -1.0))) + 0.05).abs() < 1e-6);
        let fine = volume_wheel_step(ScrollDelta::Pixels(point(px(0.0), px(4.8))));
        assert!((fine - 0.005).abs() < 1e-6);
        assert!(
            (volume_wheel_step(ScrollDelta::Pixels(point(px(0.0), px(999.0)))) - 0.10).abs() < 1e-6
        );
    }
}
