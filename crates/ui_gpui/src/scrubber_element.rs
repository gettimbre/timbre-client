//! Zero-rebuild interactive timeline scrubber reading `Arc<PlaybackClock>`.

use crate::theme::tokens_for;
use gpui::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, IntoElement, LayoutId, Length, MouseButton, MouseDownEvent, Pixels, Style,
    Window, fill, point, px, size,
};
use std::panic::Location;
use std::sync::Arc;
use timbre_client_kernel::{PlaybackClock, PlaybackState, ThemeMode};

/// Horizontal scrubber painted directly via `window.paint_quad` and
/// `window.request_animation_frame()` with zero `Entity::notify()` rebuilds.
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
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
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

        if snap.state == PlaybackState::Playing {
            window.request_animation_frame();
        }

        let clock = Arc::clone(&self.clock);
        let hitbox_clone = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox_clone.is_hovered(window)
            {
                return;
            }
            let target_ms = seek_ms_from_click(
                origin_x,
                width_px,
                f32::from(event.position.x),
                clock.snapshot().duration_ms,
            );
            clock.seek_ms(target_ms);
            window.request_animation_frame();
        });
    }
}

/// Convert a horizontal click position on the scrubber into a millisecond offset.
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
    fn maps_click_coordinates_to_clamped_seek_timestamps() {
        assert_eq!(seek_ms_from_click(100.0, 200.0, 100.0, 40_000), 0);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 200.0, 40_000), 20_000);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 350.0, 40_000), 40_000);
        assert_eq!(seek_ms_from_click(100.0, 200.0, 50.0, 40_000), 0);
    }
}
