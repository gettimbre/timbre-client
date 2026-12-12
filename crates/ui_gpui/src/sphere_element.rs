//! HiDPI 3D matrix sphere custom GPUI element (`MatrixSphereElement`).
//!
//! Projects all 12 `SphereMode` states directly through `SphereProjector` and
//! paints crisp foreshortened quads via `window.paint_quad` with zero bitmap
//! upscaling and zero `Entity::notify()` rebuilds.

use crate::frame_clock::{RepaintSlot, schedule_repaint};
use crate::theme::tokens_for_with_palette;
use gpui::{
    App, Bounds, Corners, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Length, Pixels, Style, Window, fill, point, px, size,
};
use std::panic::Location;
use std::time::{Duration, Instant};
use timbre_client_core::{SphereProjector, SphereQuad};
use timbre_client_kernel::{SmokedPalette, SphereMode, ThemeMode};

/// A repaint marks every ancestor view dirty, the root included, so the
/// sphere runs at 30 fps rather than at the display rate.
const SPHERE_FRAME_INTERVAL: Duration = Duration::from_millis(33);

struct SphereState {
    started_at: Instant,
    quads: Vec<SphereQuad>,
    repaint: RepaintSlot,
}

impl SphereState {
    fn new() -> Self {
        Self {
            started_at: Instant::now(),
            quads: Vec::with_capacity(49),
            repaint: RepaintSlot::default(),
        }
    }
}

/// Direct-painted 7x7 3D spherical lattice indicator.
pub struct MatrixSphereElement {
    id: ElementId,
    mode: SphereMode,
    size_px: f32,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
}

impl MatrixSphereElement {
    /// Construct a matrix sphere sized to `size_px x size_px`.
    pub fn new(id: impl Into<ElementId>, mode: SphereMode, size_px: f32, theme: ThemeMode) -> Self {
        Self {
            id: id.into(),
            mode,
            size_px: size_px.max(8.0),
            theme,
            song_palette: None,
            animate: true,
        }
    }

    /// Tint active crests from the current album palette when `theme` is `Song` or `Light`.
    #[must_use]
    pub fn palette(mut self, song_palette: Option<SmokedPalette>) -> Self {
        self.song_palette = song_palette;
        self
    }

    /// Control whether animation frames continue to be requested.
    #[must_use]
    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }
}

impl IntoElement for MatrixSphereElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for MatrixSphereElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        style.size.width = Length::Definite(px(self.size_px).into());
        style.size.height = Length::Definite(px(self.size_px).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(global_id) = id else {
            return;
        };
        let mode = self.mode;
        let tokens = tokens_for_with_palette(self.theme, self.song_palette);
        let animate = self.animate;

        let next = window.with_element_state::<SphereState, _>(global_id, |prev, window| {
            let mut state = prev.unwrap_or_else(SphereState::new);
            let now = Instant::now();
            let time_secs = now
                .saturating_duration_since(state.started_at)
                .as_secs_f32();
            SphereProjector::project_into(mode, time_secs, &mut state.quads);

            for tile in &state.quads {
                let quad_bounds = project_quad_bounds(bounds, *tile);
                let base_color = if tile.hot {
                    tokens.sphere_hot
                } else {
                    tokens.sphere_ink
                };
                let radius = (f32::from(quad_bounds.size.width) * 0.28).min(2.5);
                window.paint_quad(
                    fill(quad_bounds, base_color.opacity(tile.alpha))
                        .corner_radii(Corners::all(px(radius))),
                );
            }

            let next = animate.then(|| (state.repaint.clone(), now + SPHERE_FRAME_INTERVAL));
            (next, state)
        });
        if let Some((slot, due)) = next {
            schedule_repaint(window, cx, &slot, due);
        }
    }
}

/// Map a normalized [`SphereQuad`] into pixel bounds centered inside `container`.
pub fn project_quad_bounds(container: Bounds<Pixels>, quad: SphereQuad) -> Bounds<Pixels> {
    let cw = f32::from(container.size.width);
    let ch = f32::from(container.size.height);
    let side = cw.min(ch).max(1.0);
    let offset_x = f32::from(container.origin.x) + (cw - side) * 0.5;
    let offset_y = f32::from(container.origin.y) + (ch - side) * 0.5;
    let width = (quad.width_norm * side).max(1.2);
    let height = (quad.height_norm * side).max(1.2);
    let left = offset_x + quad.x_norm * side - width * 0.5;
    let top = offset_y + quad.y_norm * side - height * 0.5;
    Bounds {
        origin: point(px(left), px(top)),
        size: size(px(width), px(height)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_quad_centered_within_square_aspect_of_bounds() {
        let container = Bounds {
            origin: point(px(10.0), px(20.0)),
            size: size(px(100.0), px(60.0)),
        };
        let center_quad = SphereQuad {
            x_norm: 0.5,
            y_norm: 0.5,
            width_norm: 0.1,
            height_norm: 0.1,
            alpha: 0.9,
            hot: true,
            depth: 1.0,
        };
        let rect = project_quad_bounds(container, center_quad);
        // Side is 60px, centered horizontally inside 100px => origin_x = 10 + 20 = 30.
        // Center is (30 + 30, 20 + 30) = (60, 50); size is 6x6 => (57, 47).
        assert!((f32::from(rect.origin.x) - 57.0).abs() < 1e-3);
        assert!((f32::from(rect.origin.y) - 47.0).abs() < 1e-3);
        assert!((f32::from(rect.size.width) - 6.0).abs() < 1e-3);
        assert!((f32::from(rect.size.height) - 6.0).abs() < 1e-3);
    }
}
