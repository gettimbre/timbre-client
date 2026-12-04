//! Zero-rebuild interactive click-and-drag timeline scrubber reading
//! `Arc<PlaybackClock>`.

use crate::theme::tokens_for;
use gpui::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, IntoElement, LayoutId, Length, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Style, Window, fill, point, px, size,
};
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use timbre_client_kernel::{PlaybackClock, PlaybackState, ThemeMode};

/// Horizontal scrubber painted directly via `window.paint_quad` with full
/// click-and-drag scrubbing inside its dedicated leaf view.
pub struct ScrubberElement {
    id: ElementId,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
}

impl ScrubberElement {
    /// Construct a scrubber bound to `clock`.
    pub fn new(id: impl Into<ElementId>, clock: Arc<PlaybackClock>, theme: ThemeMode) -> Self {
        Self {
            id: id.into(),
            clock,
            theme,
        }
    }
}

impl IntoElement for ScrubberElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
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
        _cx: &mut App,
    ) {
        let dragging = match id {
            Some(global_id) => window.with_element_state::<Arc<AtomicBool>, Arc<AtomicBool>>(
                global_id,
                |prev, _| {
                    let flag = prev.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
                    (Arc::clone(&flag), flag)
                },
            ),
            None => Arc::new(AtomicBool::new(false)),
        };

        let snap = self.clock.snapshot();
        let progress = snap.progress();
        let tokens = tokens_for(self.theme);

        let origin_x = f32::from(bounds.origin.x);
        let origin_y = f32::from(bounds.origin.y);
        let width_px = f32::from(bounds.size.width);
        let height_px = f32::from(bounds.size.height);

        let track_h = 3.0_f32;
        let track_y = origin_y + (height_px - track_h) * 0.5;
        let track_bounds = Bounds {
            origin: point(bounds.origin.x, px(track_y)),
            size: size(bounds.size.width, px(track_h)),
        };
        window.paint_quad(fill(track_bounds, tokens.line_hi));

        let fill_w = (width_px * progress).clamp(0.0, width_px);
        if fill_w > 0.5 {
            let fill_bounds = Bounds {
                origin: point(bounds.origin.x, px(track_y)),
                size: size(px(fill_w), px(track_h)),
            };
            window.paint_quad(fill(fill_bounds, tokens.accent));
        }

        let thumb_bounds = Bounds {
            origin: point(
                px((origin_x + fill_w - 2.0).max(origin_x)),
                px(track_y - 3.5),
            ),
            size: size(px(4.0), px(10.0)),
        };
        window.paint_quad(fill(thumb_bounds, tokens.accent));

        if snap.state == PlaybackState::Playing || dragging.load(Ordering::Acquire) {
            window.request_animation_frame();
        }

        register_scrub_listeners(
            window,
            hitbox.clone(),
            &self.clock,
            dragging,
            origin_x,
            width_px,
        );
    }
}

fn register_scrub_listeners(
    window: &mut Window,
    hitbox: Hitbox,
    clock: &Arc<PlaybackClock>,
    dragging: Arc<AtomicBool>,
    origin_x: f32,
    width_px: f32,
) {
    let down_clock = Arc::clone(clock);
    let down_drag = Arc::clone(&dragging);
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }
        down_drag.store(true, Ordering::Release);
        let target_ms = seek_ms_from_click(
            origin_x,
            width_px,
            f32::from(event.position.x),
            down_clock.snapshot().duration_ms,
        );
        down_clock.seek_ms(target_ms);
        window.request_animation_frame();
    });

    let move_clock = Arc::clone(clock);
    let move_drag = Arc::clone(&dragging);
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _cx| {
        if phase != DispatchPhase::Bubble || !move_drag.load(Ordering::Acquire) {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            move_drag.store(false, Ordering::Release);
            return;
        }
        let target_ms = seek_ms_from_click(
            origin_x,
            width_px,
            f32::from(event.position.x),
            move_clock.snapshot().duration_ms,
        );
        move_clock.seek_ms(target_ms);
        window.request_animation_frame();
    });

    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, _cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
            dragging.store(false, Ordering::Release);
        }
    });
}

/// Convert a horizontal click or drag coordinate on the scrubber into a
/// clamped millisecond timestamp.
pub fn seek_ms_from_click(left_x: f32, width: f32, click_x: f32, duration_ms: u64) -> u64 {
    if width <= 0.0 || duration_ms == 0 {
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
    }
}
