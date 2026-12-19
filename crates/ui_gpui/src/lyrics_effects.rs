//! Active-line glyph-contour luminance, optical softness, and word painting
//! helpers for `SpringLyricsElement`.
//!
//! Never paints rectangular drop-shadow bloom pads behind lyric lines, keeping
//! typography crisp and free of hard-clipped edge fog.

use crate::lyrics_shape::{ShapedLyricLine, ShapedWord};
use crate::lyrics_sweep::paint_word_swept;
use crate::scale::px;
use crate::theme::{lyric_word_color_styled, lyric_word_glow_color};
use gpui::{Hsla, ShapedLine, Window, point};
use timbre_client_core::LyricsMotionPreset;
use timbre_client_kernel::ThemeMode;

const HALO_DIAGONALS: &[(f32, f32)] = &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];

pub(crate) struct LinePaintOpts {
    pub(crate) vp_left: f32,
    pub(crate) font_size_px: f32,
    pub(crate) halo_offset: f32,
    pub(crate) theme: ThemeMode,
    pub(crate) accent: Option<Hsla>,
    pub(crate) preset: LyricsMotionPreset,
    pub(crate) reduce_motion: bool,
}

#[expect(
    clippy::too_many_arguments,
    reason = "paints all pre-shaped words of one visible lyric line"
)]
pub(crate) fn paint_line_words(
    line: &ShapedLyricLine,
    word_progress: &[f32],
    is_active: bool,
    focus: f32,
    rest_progress: f32,
    line_top: f32,
    line_alpha: f32,
    glyph_alpha: f32,
    soften_spread: f32,
    opts: &LinePaintOpts,
    window: &mut Window,
) {
    let padding_top = (line.row_height_px - line.max_ascent - line.max_descent) * 0.5;
    let uniform_baseline = padding_top + line.max_ascent;
    let use_word_progress = opts.preset.uses_word_progress();
    let use_sweep = opts.preset.uses_sweep() && !opts.reduce_motion;
    let use_lift = opts.preset.uses_lift() && !opts.reduce_motion;
    let use_glow = opts.preset.uses_glyph_glow();
    let use_vivid_accent = opts.preset.uses_vivid_accent();
    for (word_idx, word) in line.words.iter().enumerate() {
        let progress = if is_active {
            if use_word_progress {
                word_progress.get(word_idx).copied().unwrap_or(0.0)
            } else {
                focus
            }
        } else {
            rest_progress
        };
        let lift = if is_active && use_lift {
            opts.preset.word_lift_px(opts.font_size_px, progress) * focus
        } else {
            0.0
        };
        let glow_strength = if use_vivid_accent {
            (progress * focus * 1.35).min(1.0)
        } else {
            progress * focus
        };
        let glow = (is_active && use_glow)
            .then(|| lyric_word_glow_color(opts.theme, opts.accent, glow_strength, glyph_alpha))
            .flatten();
        let wx = opts.vp_left + word.x_offset;
        let wy = line_top + word.y_offset + uniform_baseline + lift;
        if is_active && use_word_progress && use_sweep && progress > 0.005 && progress < 0.995 {
            paint_word_swept(
                word,
                wx,
                wy,
                line_top + word.y_offset,
                line.row_height_px,
                progress,
                focus,
                opts.font_size_px,
                opts.theme,
                opts.accent,
                use_vivid_accent,
                line_alpha,
                glyph_alpha,
                glow,
                opts.halo_offset,
                window,
                &mut paint_word_blended,
            );
        } else {
            let color = lyric_word_color_styled(
                opts.theme,
                opts.accent,
                is_active && use_vivid_accent,
                progress,
                line_alpha,
                glyph_alpha,
            );
            if soften_spread > 0.05 {
                paint_word_softened(
                    word,
                    wx,
                    wy,
                    color,
                    soften_spread,
                    window,
                    paint_shaped_word,
                );
            } else {
                paint_word_blended(word, wx, wy, focus, color, glow, opts.halo_offset, window);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "blends cached resting and active glyphs with optional glyph-contour luminance"
)]
fn paint_word_blended(
    word: &ShapedWord,
    origin_x: f32,
    baseline_y: f32,
    focus: f32,
    color: Hsla,
    glow: Option<Hsla>,
    halo_offset: f32,
    window: &mut Window,
) {
    let Some(active) = word.active.as_ref() else {
        paint_shaped_word(
            &word.resting,
            origin_x + word.resting_x_shift,
            baseline_y,
            color,
            window,
        );
        return;
    };
    let smooth = focus * focus * (3.0 - 2.0 * focus);
    if let Some(glow_color) = glow {
        for &(dx, dy) in HALO_DIAGONALS {
            paint_shaped_word(
                active,
                origin_x + dx * halo_offset,
                baseline_y + dy * halo_offset,
                glow_color,
                window,
            );
        }
    }
    if smooth <= 0.01 {
        paint_shaped_word(
            &word.resting,
            origin_x + word.resting_x_shift,
            baseline_y,
            color,
            window,
        );
    } else if smooth >= 0.99 {
        paint_shaped_word(active, origin_x, baseline_y, color, window);
    } else {
        let rest_color = color.opacity((1.0 - smooth) * (1.0 - 0.32 * smooth));
        let act_color = color.opacity(smooth);
        paint_shaped_word(
            &word.resting,
            origin_x + word.resting_x_shift,
            baseline_y,
            rest_color,
            window,
        );
        paint_shaped_word(active, origin_x, baseline_y, act_color, window);
    }
}

fn paint_shaped_word(
    shaped: &ShapedLine,
    origin_x: f32,
    baseline_y: f32,
    color: Hsla,
    window: &mut Window,
) {
    for run in &shaped.runs {
        for glyph in &run.glyphs {
            let glyph_origin = point(
                px(origin_x + crate::scale::design(glyph.position.x)),
                px(baseline_y + crate::scale::design(glyph.position.y)),
            );
            if glyph.is_emoji {
                let _ = window.paint_emoji(glyph_origin, run.font_id, glyph.id, shaped.font_size);
            } else {
                let _ = window.paint_glyph(
                    glyph_origin,
                    run.font_id,
                    glyph.id,
                    shaped.font_size,
                    color,
                );
            }
        }
    }
}

/// Horizontal subpixel softening spread (design px) for distant inactive lines.
pub(crate) fn optical_soften_spread(line_idx: usize, active_line: Option<usize>) -> f32 {
    let Some(active) = active_line else {
        return 0.0;
    };
    let dist = line_idx.abs_diff(active);
    if dist >= 3 {
        0.75
    } else if dist == 2 {
        0.45
    } else {
        0.0
    }
}

/// Constant-luminance 3-tap horizontal micro-spread softening serif hairlines
/// on distant dark-mode lines without shader blur.
pub(crate) fn paint_word_softened<F>(
    word: &ShapedWord,
    origin_x: f32,
    baseline_y: f32,
    color: Hsla,
    spread: f32,
    window: &mut Window,
    paint_shaped: F,
) where
    F: Fn(&ShapedLine, f32, f32, Hsla, &mut Window),
{
    let x = origin_x + word.resting_x_shift;
    paint_shaped(
        &word.resting,
        x - spread,
        baseline_y,
        color.opacity(0.19),
        window,
    );
    paint_shaped(
        &word.resting,
        x + spread,
        baseline_y,
        color.opacity(0.19),
        window,
    );
    paint_shaped(&word.resting, x, baseline_y, color.opacity(0.62), window);
}
