//! Zero-rebuild GPU atmospheric background element (`AmbientGradientElement`).
//!
//! Renders `timbre_client_core::AmbientField` at `160x100` (~30 Hz), uploads it
//! into a cached `gpui::RenderImage` for hardware bilinear upscaling, drops
//! every replaced texture via `window.drop_image`, and binds an entity release
//! hook via `window.observe_release` so the final GPU atlas tile is freed when
//! unmounted or when the host window closes.

use crate::frame_clock::{RepaintSlot, schedule_repaint};
use gpui::{
    App, AppContext, Bounds, Corners, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Length, Pixels, RenderImage, Style, Window, point,
    px, size,
};
use image::{Frame, RgbaImage};
use std::collections::VecDeque;
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use timbre_client_core::{AMBIENT_HEIGHT, AMBIENT_WIDTH, AmbientField, target_palette};
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Minimum interval between CPU field uploads (~30 Hz keeps CPU under 0.3 ms/frame).
pub const AMBIENT_FRAME_INTERVAL: Duration = Duration::from_millis(33);

static RELEASE_DROPPED_IMAGES: AtomicU64 = AtomicU64::new(0);

#[cfg(all(test, feature = "spike"))]
pub(crate) fn release_dropped_image_count() -> u64 {
    RELEASE_DROPPED_IMAGES.load(Ordering::Acquire)
}

struct AmbientGpuState {
    field: AmbientField,
    started_at: Instant,
    last_upload: Option<Instant>,
    scheduled: RepaintSlot,
    last_theme: ThemeMode,
    last_palette: Option<SmokedPalette>,
    image: Option<Arc<RenderImage>>,
    retired: VecDeque<Arc<RenderImage>>,
}

impl AmbientGpuState {
    fn new(theme: ThemeMode, palette: Option<SmokedPalette>) -> Self {
        let mut field = AmbientField::new();
        field.snap_to(theme, palette);
        Self {
            field,
            started_at: Instant::now(),
            last_upload: None,
            scheduled: RepaintSlot::default(),
            last_theme: theme,
            last_palette: palette,
            image: None,
            retired: VecDeque::with_capacity(3),
        }
    }
}

/// Full-bleed atmospheric background painter driven by a 30 Hz timer inside
/// its own leaf view, snapping immediately on theme mode changes.
pub struct AmbientGradientElement {
    id: ElementId,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
    snap_palette: bool,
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
            snap_palette: false,
        }
    }

    /// Pause glacial drift when the host window is hidden or paused.
    #[must_use]
    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }

    /// Snap palette changes in one frame instead of crossfading (reduced motion).
    #[must_use]
    pub fn snap_palette(mut self, snap: bool) -> Self {
        self.snap_palette = snap;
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
        cx: &mut App,
    ) {
        let Some(global_id) = id else {
            return;
        };
        let theme = self.theme;
        let song_palette = self.song_palette;
        let animate = self.animate;
        let snap_palette = self.snap_palette;

        let state_entity = window
            .with_element_state::<Entity<AmbientGpuState>, Entity<AmbientGpuState>>(
                global_id,
                |prev, _window| {
                    let entity = prev.unwrap_or_else(|| {
                        let created = cx.new(|_| AmbientGpuState::new(theme, song_palette));
                        // Drop the final GPU sprite-atlas tile when this element unmounts
                        // or when the window closes so textures never leak.
                        cx.observe_release(&created, |state, cx| {
                            if let Some(img) = state.image.take() {
                                cx.drop_image(img, None);
                                RELEASE_DROPPED_IMAGES.fetch_add(1, Ordering::AcqRel);
                            }
                            for stale in state.retired.drain(..) {
                                cx.drop_image(stale, None);
                                RELEASE_DROPPED_IMAGES.fetch_add(1, Ordering::AcqRel);
                            }
                        })
                        .detach();
                        created
                    });
                    (entity.clone(), entity)
                },
            );

        let (image, old_image, next_due) = state_entity.update(cx, |state, _cx| {
            let now = Instant::now();
            let mode_changed = state.last_theme != theme;
            let palette_changed = state.last_palette != song_palette;
            let snap_now = should_snap_ambient(
                state.last_theme,
                state.last_palette,
                theme,
                song_palette,
                snap_palette,
            );
            let target = target_palette(theme, song_palette);
            let transitioning = !snap_now && !stops_converged(state.field.current_stops(), target);
            let dirty = state.image.is_none() || mode_changed || palette_changed;
            let elapsed = state.last_upload.map_or(AMBIENT_FRAME_INTERVAL, |prev_at| {
                now.saturating_duration_since(prev_at)
            });
            let active = animate || transitioning;

            let mut evicted = None;
            if should_refresh_frame(elapsed, dirty, active) {
                let time_secs = now
                    .saturating_duration_since(state.started_at)
                    .as_secs_f32();
                let dt_secs = if state.last_upload.is_some() {
                    elapsed.as_secs_f32()
                } else {
                    0.033
                };
                // GPUI's DX11 swapchain is premultiplied with additive alpha
                // (SrcBlendAlpha = ONE, DestBlendAlpha = ONE). Dark uses 246
                // (0.965) and Light uses 240 (0.941) so bright windows behind
                // the app cannot invert shell elevation or cut dark glyph halos.
                let alpha = if theme == ThemeMode::Light { 240 } else { 246 };
                let bgra = step_ambient_field(
                    &mut state.field,
                    state.last_theme,
                    state.last_palette,
                    theme,
                    song_palette,
                    snap_palette,
                    time_secs,
                    dt_secs,
                    alpha,
                );
                if let Some(next_image) = build_render_image(bgra) {
                    if let Some(prev) = state.image.replace(next_image) {
                        state.retired.push_back(prev);
                        if state.retired.len() > 2 {
                            evicted = state.retired.pop_front();
                        }
                    }
                    state.last_upload = Some(now);
                    state.last_theme = theme;
                    state.last_palette = song_palette;
                }
            }
            let converged = stops_converged(state.field.current_stops(), target);
            let due = ambient_next_repaint(now, state.last_upload, animate, converged);
            (state.image.clone(), evicted, due)
        });

        if let Some(stale) = old_image {
            let _ = window.drop_image(stale);
        }
        if let Some(due) = next_due {
            let slot = state_entity.read(cx).scheduled.clone();
            schedule_repaint(window, cx, &slot, due);
        }
        if let Some(render_image) = image {
            let paint_bounds = overscan_bounds(bounds);
            let _ = window.paint_image(paint_bounds, Corners::all(px(0.0)), render_image, 0, false);
        }
    }
}

/// Expand the painted quad by one source texel per edge so GPUI's unpadded
/// sprite-atlas bilinear sampler never bleeds adjacent/transparent atlas pixels
/// into the visible viewport perimeter (clipped by the parent's `overflow_hidden`).
fn overscan_bounds(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let inner_w = f32::from(u16::try_from(AMBIENT_WIDTH.saturating_sub(2)).unwrap_or(158));
    let inner_h = f32::from(u16::try_from(AMBIENT_HEIGHT.saturating_sub(2)).unwrap_or(98));
    let pad_x = bounds.size.width / inner_w;
    let pad_y = bounds.size.height / inner_h;
    Bounds {
        origin: point(bounds.origin.x - pad_x, bounds.origin.y - pad_y),
        size: size(
            bounds.size.width + pad_x * 2.0,
            bounds.size.height + pad_y * 2.0,
        ),
    }
}

/// Returns `true` when an ambient transition must snap immediately (any theme
/// mode switch, or any palette switch while reduced motion is active).
pub fn should_snap_ambient(
    last_theme: ThemeMode,
    last_palette: Option<SmokedPalette>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    snap_palette: bool,
) -> bool {
    last_theme != theme || (snap_palette && last_palette != song_palette)
}

/// Apply snap-vs-crossfade rules and render one ambient frame into `field`.
#[expect(
    clippy::too_many_arguments,
    reason = "ambient frame step compares previous and next theme/palette state alongside timing"
)]
pub fn step_ambient_field(
    field: &mut AmbientField,
    last_theme: ThemeMode,
    last_palette: Option<SmokedPalette>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    snap_palette: bool,
    time_secs: f32,
    dt_secs: f32,
    alpha: u8,
) -> &[u8] {
    if should_snap_ambient(last_theme, last_palette, theme, song_palette, snap_palette) {
        field.snap_to(theme, song_palette);
    }
    field.render_bgra_with_alpha(theme, song_palette, time_secs, dt_secs, alpha)
}

/// Returns `true` when `current` stops are within 0.75 RGB units of `target`.
pub fn stops_converged(current: [[f32; 3]; 3], target: SmokedPalette) -> bool {
    current.iter().zip(target.stops.iter()).all(|(cur, tgt)| {
        (cur[0] - f32::from(tgt.r)).abs() < 0.75
            && (cur[1] - f32::from(tgt.g)).abs() < 0.75
            && (cur[2] - f32::from(tgt.b)).abs() < 0.75
    })
}

/// Compute the next ambient repaint deadline, or `None` when idle and settled.
pub fn ambient_next_repaint(
    now: Instant,
    last_upload: Option<Instant>,
    animate: bool,
    converged: bool,
) -> Option<Instant> {
    (animate || !converged).then(|| last_upload.unwrap_or(now) + AMBIENT_FRAME_INTERVAL)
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
        assert!(stops_converged(
            field.current_stops(),
            SmokedPalette::MONO_DARK
        ));

        let raw = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1580.0), px(980.0)),
        };
        let padded = overscan_bounds(raw);
        assert!((f32::from(padded.origin.x) + 10.0).abs() < 0.01);
        assert!((f32::from(padded.origin.y) + 10.0).abs() < 0.01);
        assert!((f32::from(padded.size.width) - 1600.0).abs() < 0.01);
        assert!((f32::from(padded.size.height) - 1000.0).abs() < 0.01);
    }
}
