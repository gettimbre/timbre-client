//! Interlude / instrumental breathing dots (`...`) rendered natively with
//! `paint_quad` and optional GPU `paint_drop_shadows` Aura glow.

use crate::scale::px;
use crate::theme::{lyric_dot_color, lyric_line_bloom_color};
use gpui::{Bounds, BoxShadow, Corners, Hsla, Window, fill, point, size};
use timbre_client_core::{InterludeGap, interlude_dot_states};
use timbre_client_kernel::ThemeMode;

/// Paint the three sequential breathing interlude dots inside a reserved gap row.
#[expect(
    clippy::too_many_arguments,
    reason = "dot painter takes gap timing, viewport slot origin, typography scale, theme, and playback state"
)]
pub(crate) fn paint_interlude_dots(
    gap: &InterludeGap,
    position_ms: u64,
    offset_ms: i32,
    origin_x: f32,
    center_y: f32,
    font_size_px: f32,
    edge_alpha: f32,
    theme: ThemeMode,
    accent: Option<Hsla>,
    playing: bool,
    reduce_motion: bool,
    window: &mut Window,
) {
    let Some(effective_ms) =
        timbre_client_core::effective_lyrics_position_ms(position_ms, offset_ms)
    else {
        return;
    };
    let Some(dots) = interlude_dot_states(gap, effective_ms, playing, reduce_motion) else {
        return;
    };
    if edge_alpha <= 0.01 {
        return;
    }

    let diameter = (font_size_px * 0.30).clamp(6.0, 10.0);
    let spacing = diameter * 1.15;
    let blur = px(diameter * 1.4);

    for (idx, dot) in dots.iter().enumerate() {
        let a = (dot.alpha * edge_alpha).clamp(0.0, 1.0);
        if a <= 0.01 {
            continue;
        }
        let d = diameter * dot.scale;
        let r = d * 0.5;
        #[expect(clippy::cast_precision_loss, reason = "dot index is strictly in 0..3")]
        let idx_f = idx as f32;
        let cx = origin_x + r + idx_f * (diameter + spacing);
        let cy = center_y + dot.y_offset_px;
        let bounds = Bounds {
            origin: point(px(cx - r), px(cy - r)),
            size: size(px(d), px(d)),
        };
        let corners = Corners::all(px(r));

        if let Some(bloom) = lyric_line_bloom_color(theme, accent, dot.glow * 1.25, edge_alpha) {
            let shadow = BoxShadow {
                color: bloom,
                offset: point(px(0.0), px(0.0)),
                blur_radius: blur,
                spread_radius: px(d * 0.18),
                inset: false,
            };
            window.paint_drop_shadows(bounds, corners, &[shadow]);
        }

        let color = lyric_dot_color(theme, accent, a);
        let mut quad = fill(bounds, color);
        quad.corner_radii = corners;
        window.paint_quad(quad);
    }
}
