//! Zero-reshape feathered left-to-right word sweep via GPUI `ContentMask`.
//!
//! Renders an active word's dim base plus a lit interior and three narrow
//! feathered transition strips (`0.75 / 0.50 / 0.25`) clipped cleanly in
//! screen space. Works identically across Latin, Cyrillic, and CJK fallbacks
//! without re-shaping glyphs or churning the sprite atlas.

use crate::lyrics_shape::ShapedWord;
use crate::scale::px;
use crate::theme::lyric_word_color_styled;
use gpui::{Bounds, ContentMask, Hsla, Pixels, Window, point, size};
use timbre_client_core::eased_sweep_progress;
use timbre_client_kernel::ThemeMode;

const FEATHER_BANDS: [f32; 3] = [0.75, 0.50, 0.25];

/// Paint a single glyph word using a 3-step feathered horizontal wipe mask.
#[expect(
    clippy::too_many_arguments,
    reason = "sweep mask requires word geometry, theme colors, accent tint, focus, font size, and glyph painter"
)]
pub(crate) fn paint_word_swept<F>(
    word: &ShapedWord,
    origin_x: f32,
    baseline_y: f32,
    top_y: f32,
    band_height: f32,
    progress: f32,
    focus: f32,
    font_size_px: f32,
    theme: ThemeMode,
    accent: Option<Hsla>,
    vivid_accent: bool,
    line_alpha: f32,
    glyph_alpha: f32,
    glow: Option<Hsla>,
    halo_offset: f32,
    window: &mut Window,
    paint_word: &mut F,
) where
    F: FnMut(&ShapedWord, f32, f32, f32, Hsla, Option<Hsla>, f32, &mut Window),
{
    let dim_color =
        lyric_word_color_styled(theme, accent, vivid_accent, 0.0, line_alpha, glyph_alpha);
    let lit_color =
        lyric_word_color_styled(theme, accent, vivid_accent, 1.0, line_alpha, glyph_alpha);
    let word_width = word.width_px.max(1.0);
    let feather_w = (font_size_px * 0.65)
        .clamp(14.0, 26.0)
        .min(word_width * 0.9);
    let sweep = eased_sweep_progress(progress);
    let sweep_x = origin_x + word_width * sweep;
    let feather_start = sweep_x - feather_w * 0.5;
    let band_w = feather_w / 3.0;
    let pad_y = (font_size_px * 0.35).max(8.0);
    let clip_top = top_y - pad_y;
    let clip_h = band_height + pad_y * 2.0;

    // 1. Full dim base across the entire word (no clip).
    paint_word(
        word,
        origin_x,
        baseline_y,
        focus,
        dim_color,
        glow,
        halo_offset,
        window,
    );

    // 2. Solid lit interior to the left of the feather edge.
    let solid_right = feather_start.max(origin_x);
    let solid_w = solid_right - origin_x;
    if solid_w > 0.5 {
        let mask = ContentMask {
            bounds: Bounds {
                origin: point(px(origin_x - 2.0), px(clip_top)),
                size: size(px(solid_w + 2.0), px(clip_h)),
            },
        };
        window.with_content_mask(Some(mask), |window| {
            paint_word(
                word,
                origin_x,
                baseline_y,
                focus,
                lit_color,
                None,
                halo_offset,
                window,
            );
        });
    }

    // 3. Three feathered transition strips smoothing the leading wipe edge.
    let word_right = origin_x + word_width + 2.0;
    for (idx, &band_alpha) in FEATHER_BANDS.iter().enumerate() {
        #[expect(
            clippy::cast_precision_loss,
            reason = "feather strip index is strictly in 0..3"
        )]
        let idx_f = idx as f32;
        let x0 = (feather_start + idx_f * band_w).max(origin_x - 2.0);
        let x1 = (feather_start + (idx_f + 1.0) * band_w).min(word_right);
        if x1 <= x0 + 0.25 {
            continue;
        }
        let strip_color = lyric_word_color_styled(
            theme,
            accent,
            vivid_accent,
            band_alpha,
            line_alpha,
            glyph_alpha,
        );
        let mask = ContentMask {
            bounds: Bounds::<Pixels> {
                origin: point(px(x0), px(clip_top)),
                size: size(px(x1 - x0), px(clip_h)),
            },
        };
        window.with_content_mask(Some(mask), |window| {
            paint_word(
                word,
                origin_x,
                baseline_y,
                focus,
                strip_color,
                None,
                halo_offset,
                window,
            );
        });
    }
}
