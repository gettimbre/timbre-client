//! Pre-shaping and zero-reshape glyph painting helpers for `SpringLyricsElement`.

use crate::theme::lyric_word_color;
use gpui::{
    Bounds, FontWeight, Hsla, Pixels, ShapedLine, SharedString, TextRun, Window, point, px,
};
use timbre_client_core::{LyricsEngine, viewport_edge_alpha};
use timbre_client_kernel::ThemeMode;

/// Maximum vertical micro-lift applied to an illuminated word on the active line.
pub const ACTIVE_WORD_LIFT_PX: f32 = 2.2;
const VIEWPORT_FOCUS_FRACTION: f32 = 0.36;
const EDGE_FADE_MARGIN_PX: f32 = 76.0;

pub(crate) struct ShapedWord {
    pub(crate) shaped: ShapedLine,
    pub(crate) x_offset: f32,
}

pub(crate) struct ShapedLyricLine {
    pub(crate) start_ms: Option<u64>,
    pub(crate) words: Vec<ShapedWord>,
}

/// Pre-shape every word of `engine` once per track load or font size change.
pub(crate) fn shape_lyrics_once(
    engine: &LyricsEngine,
    font_size_px: f32,
    window: &Window,
) -> Vec<ShapedLyricLine> {
    let mut font = window.text_style().font();
    font.weight = FontWeight::SEMIBOLD;
    let font_size = px(font_size_px);
    let make_run = |len: usize| TextRun {
        len,
        font: font.clone(),
        color: Hsla::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let space_width = f32::from(
        window
            .text_system()
            .shape_line(
                SharedString::new_static(" "),
                font_size,
                &[make_run(1)],
                None,
            )
            .width,
    );

    let mut shaped_lines = Vec::with_capacity(engine.line_count());
    for line in &engine.track().lines {
        let tokens: Vec<&str> = if line.words.is_empty() {
            line.text.split_whitespace().collect()
        } else {
            line.words.iter().map(|cue| cue.text.as_str()).collect()
        };
        let mut cursor_x = 0.0_f32;
        let mut shaped_words = Vec::with_capacity(tokens.len());
        for (idx, token) in tokens.iter().enumerate() {
            let text = SharedString::from((*token).to_owned());
            let run = make_run(text.len());
            let shaped = window
                .text_system()
                .shape_line(text, font_size, &[run], None);
            let width = f32::from(shaped.width);
            shaped_words.push(ShapedWord {
                shaped,
                x_offset: cursor_x,
            });
            cursor_x += width;
            if idx + 1 < tokens.len() && !token.ends_with(char::is_whitespace) {
                cursor_x += space_width;
            }
        }
        shaped_lines.push(ShapedLyricLine {
            start_ms: line.start_ms,
            words: shaped_words,
        });
    }
    shaped_lines
}

#[expect(
    clippy::too_many_arguments,
    reason = "painting visible lyric lines requires viewport geometry, timing, and theme directly"
)]
pub(crate) fn paint_visible_lines(
    shaped_lines: &[ShapedLyricLine],
    engine: &LyricsEngine,
    position_ms: u64,
    duration_ms: u64,
    active_line: Option<usize>,
    bounds: Bounds<Pixels>,
    scroll_y: f32,
    line_height_px: f32,
    theme: ThemeMode,
    targets: &mut Vec<(u64, f32, f32)>,
    window: &mut Window,
) {
    let vp_left = f32::from(bounds.origin.x);
    let vp_top = f32::from(bounds.origin.y);
    let vp_height = f32::from(bounds.size.height);
    let vp_bottom = vp_top + vp_height;

    for (line_idx, shaped_line) in shaped_lines.iter().enumerate() {
        let row_f = f32::from(u16::try_from(line_idx).unwrap_or(u16::MAX));
        let line_top = vp_top + row_f * line_height_px - scroll_y;
        let line_bottom = line_top + line_height_px;
        if line_bottom < vp_top || line_top > vp_bottom {
            continue;
        }
        if let Some(start_ms) = shaped_line.start_ms {
            targets.push((start_ms, line_top, line_bottom));
        }
        let local_center = (line_top - vp_top) + line_height_px * 0.5;
        let edge_alpha = viewport_edge_alpha(local_center, vp_height, EDGE_FADE_MARGIN_PX);
        if edge_alpha <= 0.01 {
            continue;
        }
        let is_active = active_line == Some(line_idx);
        let line_alpha = line_distance_alpha(line_idx, active_line);
        let word_states = engine.word_progress(line_idx, position_ms, duration_ms);

        for (word_idx, word) in shaped_line.words.iter().enumerate() {
            let progress = if is_active {
                word_states.get(word_idx).map_or(0.0, |w| w.progress)
            } else if active_line.is_some_and(|act| line_idx < act) {
                1.0
            } else {
                0.0
            };
            let lift = if is_active {
                -ACTIVE_WORD_LIFT_PX * progress
            } else {
                0.0
            };
            let color = lyric_word_color(theme, progress, line_alpha, edge_alpha);
            paint_shaped_word(
                &word.shaped,
                vp_left + word.x_offset,
                line_top + lift,
                line_height_px,
                color,
                window,
            );
        }
    }
}

fn paint_shaped_word(
    shaped: &ShapedLine,
    origin_x: f32,
    origin_y: f32,
    line_height_px: f32,
    color: Hsla,
    window: &mut Window,
) {
    let ascent = f32::from(shaped.ascent);
    let descent = f32::from(shaped.descent);
    let padding_top = (line_height_px - ascent - descent) * 0.5;
    let baseline_y = origin_y + padding_top + ascent;
    for run in &shaped.runs {
        for glyph in &run.glyphs {
            let glyph_origin = point(
                px(origin_x + f32::from(glyph.position.x)),
                px(baseline_y + f32::from(glyph.position.y)),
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

/// Target vertical scroll offset keeping `active_line` centered around 36% of
/// the viewport height.
pub fn target_scroll_offset(active_line: usize, line_height_px: f32, viewport_height: f32) -> f32 {
    let row = f32::from(u16::try_from(active_line).unwrap_or(u16::MAX));
    row * line_height_px - viewport_height * VIEWPORT_FOCUS_FRACTION
}

/// Visual opacity attenuation based on distance from the active lyric line.
pub fn line_distance_alpha(line_idx: usize, active_line: Option<usize>) -> f32 {
    match active_line {
        Some(active) if active == line_idx => 1.0,
        Some(active) if active.abs_diff(line_idx) == 1 => 0.62,
        Some(_) => 0.34,
        None => 0.52,
    }
}

/// Resolve a click Y coordinate to the clicked line's start timestamp.
pub fn resolve_clicked_timestamp(targets: &[(u64, f32, f32)], click_y: f32) -> Option<u64> {
    targets
        .iter()
        .find(|&&(_, top, bottom)| click_y >= top && click_y <= bottom)
        .map(|&(start_ms, _, _)| start_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_scroll_target_line_attenuation_and_click_to_seek_hit_testing() {
        let target = target_scroll_offset(4, 48.0, 400.0);
        assert!((target - (192.0 - 144.0)).abs() < 1e-4);

        assert_eq!(line_distance_alpha(3, Some(3)), 1.0);
        assert!(line_distance_alpha(2, Some(3)) > line_distance_alpha(0, Some(3)));

        let targets = vec![(1_000, 100.0, 148.0), (4_200, 148.0, 196.0)];
        assert_eq!(resolve_clicked_timestamp(&targets, 120.0), Some(1_000));
        assert_eq!(resolve_clicked_timestamp(&targets, 175.0), Some(4_200));
        assert_eq!(resolve_clicked_timestamp(&targets, 250.0), None);
    }
}
