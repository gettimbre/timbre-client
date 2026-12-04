//! Zero-rebuild GPU atmospheric background element (`AmbientGradientElement`).
//!
//! Renders `timbre_client_core::AmbientField` at `160x100` (~30 Hz), uploads it
//! into a cached `gpui::RenderImage` for hardware bilinear upscaling, and drops
//! every replaced texture via `window.drop_image` so GPU memory never leaks.

use gpui::{
    App, Bounds, Corners, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Length, Pixels, RenderImage, Style, Window, px,
};
use image::{Frame, RgbaImage};
use std::panic::Location;
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_core::{AMBIENT_HEIGHT, AMBIENT_WIDTH, AmbientField};
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Minimum interval between CPU field uploads (~30 Hz keeps CPU under 0.3 ms/frame).
pub const AMBIENT_FRAME_INTERVAL: Duration = Duration::from_millis(33);

struct AmbientState {
    field: AmbientField,
    started_at: Instant,
    last_upload: Option<Instant>,
    last_theme: ThemeMode,
    last_palette: Option<SmokedPalette>,
    image: Option<Arc<RenderImage>>,
}

impl AmbientState {
    fn new(theme: ThemeMode, palette: Option<SmokedPalette>) -> Self {
        Self {
            field: AmbientField::new(),
            started_at: Instant::now(),
            last_upload: None,
            last_theme: theme,
            last_palette: palette,
            image: None,
        }
    }
}

/// Full-bleed atmospheric background painter driven purely by
/// `window.request_animation_frame()` with zero `Entity::notify()` rebuilds.
pub struct AmbientGradientElement {
    id: ElementId,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
}

impl AmbientGradientElement {
    /// Construct a new ambient background element.
    pub fn new(
        id: impl Into<ElementId>,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
    ) -> Self {
        Self {
            id: id.into(),
            theme,
            song_palette,
            animate: true,
        }
    }

    /// Pause glacial drift when the host window is hidden or paused.
    #[must_use]
    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }
}

impl IntoElement for AmbientGradientElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for AmbientGradientElement {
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
        style.size.width = Length::Definite(gpui::relative(1.0));
        style.size.height = Length::Definite(gpui::relative(1.0));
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
        _cx: &mut App,
    ) {
        let Some(global_id) = id else {
            return;
        };
        let theme = self.theme;
        let song_palette = self.song_palette;
        let animate = self.animate;

        let image = window.with_element_state::<AmbientState, Option<Arc<RenderImage>>>(
            global_id,
            |prev, window| {
                let mut state = prev.unwrap_or_else(|| AmbientState::new(theme, song_palette));
                let now = Instant::now();
                let dirty = state.image.is_none()
                    || state.last_theme != theme
                    || state.last_palette != song_palette;
                let elapsed = state.last_upload.map_or(AMBIENT_FRAME_INTERVAL, |prev_at| {
                    now.saturating_duration_since(prev_at)
                });

                if should_refresh_frame(elapsed, dirty, animate) {
                    let time_secs = now
                        .saturating_duration_since(state.started_at)
                        .as_secs_f32();
                    let dt_secs = if state.last_upload.is_some() {
                        elapsed.as_secs_f32()
                    } else {
                        0.033
                    };
                    let bgra = state
                        .field
                        .render_bgra(theme, song_palette, time_secs, dt_secs);
                    if let Some(next_image) = build_render_image(bgra) {
                        if let Some(old_image) = state.image.replace(next_image) {
                            let _ = window.drop_image(old_image);
                        }
                        state.last_upload = Some(now);
                        state.last_theme = theme;
                        state.last_palette = song_palette;
                    }
                }

                if animate {
                    window.request_animation_frame();
                }

                let current = state.image.clone();
                (current, state)
            },
        );

        if let Some(render_image) = image {
            let _ = window.paint_image(bounds, Corners::all(px(0.0)), render_image, 0, false);
        }
    }
}

/// Decide whether the `160x100` ambient texture should be re-rendered on this frame.
pub fn should_refresh_frame(elapsed: Duration, dirty: bool, animate: bool) -> bool {
    dirty || (animate && elapsed >= AMBIENT_FRAME_INTERVAL)
}

/// Build a GPUI `RenderImage` from a `160x100` BGRA8 pixel buffer.
pub fn build_render_image(bgra_bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let width = u32::try_from(AMBIENT_WIDTH).ok()?;
    let height = u32::try_from(AMBIENT_HEIGHT).ok()?;
    let buffer = RgbaImage::from_raw(width, height, bgra_bytes.to_vec())?;
    let frame = Frame::new(buffer);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_core::AMBIENT_BYTE_LEN;

    #[test]
    fn throttle_skips_sub_33ms_frames_unless_dirty_and_builds_valid_render_image() {
        assert!(!should_refresh_frame(
            Duration::from_millis(16),
            false,
            true
        ));
        assert!(should_refresh_frame(Duration::from_millis(33), false, true));
        assert!(should_refresh_frame(Duration::from_millis(5), true, false));
        assert!(!should_refresh_frame(
            Duration::from_millis(100),
            false,
            false
        ));

        let mut field = AmbientField::new();
        let bytes = field.render_bgra(ThemeMode::Mono, None, 1.0, 0.033);
        assert_eq!(bytes.len(), AMBIENT_BYTE_LEN);
        let img = build_render_image(bytes).expect("160x100 BGRA must construct RenderImage");
        assert_eq!(img.frame_count(), 1);
        assert_eq!(img.as_bytes(0).map(<[u8]>::len), Some(AMBIENT_BYTE_LEN));
    }
}
