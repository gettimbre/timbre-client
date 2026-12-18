//! Pre-shaping and zero-reshape glyph painting helpers for `SpringLyricsElement`.

use crate::scale::px;
use crate::theme::lyric_word_color;
use gpui::{Bounds, FontWeight, Hsla, Pixels, ShapedLine, SharedString, TextRun, Window, point};
use timbre_client_core::{LyricsEngine, seek_position_for_lyric, viewport_edge_alpha};
use timbre_client_kernel::{LyricsLine, ThemeMode};

/// Maximum vertical micro-lift applied to an illuminated word on the active line.
pub const ACTIVE_WORD_LIFT_PX: f32 = 2.2;
const VIEWPORT_FOCUS_FRACTION: f32 = 0.36;
const EDGE_FADE_MARGIN_PX: f32 = 76.0;

pub(crate) struct ShapedWord {
    pub(crate) shaped: ShapedLine,
    pub(crate) x_offset: f32,
    pub(crate) y_offset: f32,
}

pub(crate) struct ShapedLyricLine {
    pub(crate) start_ms: Option<u64>,
    pub(crate) top_y: f32,
    pub(crate) height_px: f32,
    pub(crate) row_height_px: f32,
    pub(crate) max_ascent: f32,
    pub(crate) max_descent: f32,
    pub(crate) words: Vec<ShapedWord>,
}

/// Extract display tokens and whether synthetic inter-word spaces should be
/// inserted during layout.
///
/// Timbre server's Enhanced LRC parser emits verbatim spans whose concatenation
/// equals `line.text` (including syllable fragments like `["Hold ", "on", "to "]`
/// and leading-space fragments like `["Hold", " onto"]`). Verbatim spans are
/// laid out back-to-back with zero synthetic spaces; pre-trimmed word tokens
/// and plain synced lines receive space gaps between adjacent tokens.
pub fn line_word_tokens(line: &LyricsLine) -> (Vec<&str>, bool) {
    if line.words.is_empty() {
        return (line.text.split_whitespace().collect(), true);
    }
    let tokens: Vec<&str> = line.words.iter().map(|cue| cue.text.as_str()).collect();
    let has_whitespace = tokens
        .iter()
        .any(|token| token.chars().any(char::is_whitespace));
    let total_len: usize = tokens.iter().map(|token| token.len()).sum();
    let matches_line = total_len == line.text.len() && {
        let mut cursor = 0;
        tokens.iter().all(|token| {
            let ok = line
                .text
                .get(cursor..cursor + token.len())
                .is_some_and(|slice| slice == *token);
            cursor += token.len();
            ok
        })
    };
    let insert_spaces = !has_whitespace && !matches_line;
    (tokens, insert_spaces)
}

/// Pre-shape every word of `engine` once per track load, font size, or width change,
/// wrapping long lines into visual sub-rows inside `max_width_px`.
pub(crate) fn shape_lyrics_once(
    engine: &LyricsEngine,
    font_size_px: f32,
    line_height_px: f32,
    max_width_px: f32,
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
    let space_width = crate::scale::design(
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
    let wrap_limit = if max_width_px.is_finite() && max_width_px > 48.0 {
        max_width_px
    } else {
        f32::INFINITY
    };
    let sub_row_h = (font_size_px * 1.34).clamp(18.0, line_height_px);
    let line_gap = (line_height_px - sub_row_h).max(6.0);

    let mut shaped_lines = Vec::with_capacity(engine.line_count());
    let mut total_y = 0.0_f32;
    for line in &engine.track().lines {
        let (tokens, insert_spaces) = line_word_tokens(line);
        let mut cursor_x = 0.0_f32;
        let mut cursor_y = 0.0_f32;
        let mut max_ascent = 0.0_f32;
        let mut max_descent = 0.0_f32;
        let mut shaped_words = Vec::with_capacity(tokens.len());

        for (idx, token) in tokens.iter().enumerate() {
            let text = SharedString::from((*token).to_owned());
            let run = make_run(text.len());
            let shaped = window
                .text_system()
                .shape_line(text, font_size, &[run], None);
            max_ascent = max_ascent.max(crate::scale::design(shaped.ascent));
            max_descent = max_descent.max(crate::scale::design(shaped.descent));
            let width = crate::scale::design(shaped.width);
            if cursor_x > 0.0 && cursor_x + width > wrap_limit {
                cursor_x = 0.0;
                cursor_y += sub_row_h;
            }
            shaped_words.push(ShapedWord {
                shaped,
                x_offset: cursor_x,
                y_offset: cursor_y,
            });
            cursor_x += width;
            if insert_spaces && idx + 1 < tokens.len() {
                cursor_x += space_width;
            }
        }
        let height_px = (cursor_y + sub_row_h + line_gap).max(line_height_px);
        shaped_lines.push(ShapedLyricLine {
            start_ms: line.start_ms,
            top_y: total_y,
            height_px,
            row_height_px: sub_row_h,
            max_ascent,
            max_descent,
            words: shaped_words,
        });
        total_y += height_px;
    }
    shaped_lines
}

/// Total vertical content height across all wrapped lyric lines.
pub(crate) fn lyrics_content_height(shaped_lines: &[ShapedLyricLine]) -> f32 {
    shaped_lines
        .last()
        .map_or(0.0, |line| line.top_y + line.height_px)
}

/// Target vertical scroll offset keeping wrapped `active_line` centered around 36% of viewport.
pub(crate) fn target_scroll_for_line(
    shaped_lines: &[ShapedLyricLine],
    active_line: usize,
    line_height_px: f32,
    viewport_height: f32,
) -> f32 {
    shaped_lines.get(active_line).map_or_else(
        || target_scroll_offset(active_line, line_height_px, viewport_height),
        |line| line.top_y - viewport_height * VIEWPORT_FOCUS_FRACTION,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "painting visible lyric lines requires viewport geometry, timing, and theme directly"
)]
pub(crate) fn paint_visible_lines(
    shaped_lines: &[ShapedLyricLine],
    engine: &LyricsEngine,
    position_ms: u64,
    offset_ms: i32,
    duration_ms: u64,
    active_line: Option<usize>,
    bounds: Bounds<Pixels>,
    scroll_y: f32,
    intro_alpha: f32,
    theme: ThemeMode,
    targets: &mut Vec<(u64, f32, f32)>,
    window: &mut Window,
) {
    let vp_left = crate::scale::design(bounds.origin.x);
    let vp_top = crate::scale::design(bounds.origin.y);
    let vp_height = crate::scale::design(bounds.size.height);
    let vp_bottom = vp_top + vp_height;

    for (line_idx, shaped_line) in shaped_lines.iter().enumerate() {
        let line_top = vp_top + shaped_line.top_y - scroll_y;
        let line_bottom = line_top + shaped_line.height_px;
        if line_bottom < vp_top || line_top > vp_bottom {
            continue;
        }
        let local_center = (line_top - vp_top) + shaped_line.height_px * 0.5;
        let edge_alpha = viewport_edge_alpha(local_center, vp_height, EDGE_FADE_MARGIN_PX);
        if edge_alpha <= 0.01 {
            continue;
        }
        if let Some(start_ms) = shaped_line.start_ms {
            targets.push((
                seek_position_for_lyric(start_ms, offset_ms),
                line_top,
                line_bottom,
            ));
        }
        let glyph_alpha = (edge_alpha * intro_alpha).clamp(0.0, 1.0);
        if glyph_alpha <= 0.01 {
            continue;
        }

        let is_active = active_line == Some(line_idx);
        let line_alpha = line_distance_alpha(line_idx, active_line);
        let active_words = is_active.then(|| {
            engine.word_progress_with_offset(line_idx, position_ms, offset_ms, duration_ms)
        });
        let past_line = active_line.is_some_and(|act| line_idx < act);
        let padding_top =
            (shaped_line.row_height_px - shaped_line.max_ascent - shaped_line.max_descent) * 0.5;
        let uniform_baseline = padding_top + shaped_line.max_ascent;

        for (word_idx, word) in shaped_line.words.iter().enumerate() {
            let progress = match &active_words {
                Some(words) => words.get(word_idx).map_or(0.0, |w| w.progress),
                None if past_line => 1.0,
                None => 0.0,
            };
            let lift = if is_active {
                -ACTIVE_WORD_LIFT_PX * progress
            } else {
                0.0
            };
            let color = lyric_word_color(theme, progress, line_alpha, glyph_alpha);
            paint_shaped_word(
                &word.shaped,
                vp_left + word.x_offset,
                line_top + word.y_offset + uniform_baseline + lift,
                color,
                window,
            );
        }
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
    use timbre_client_kernel::WordCue;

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

    #[test]
    fn preserves_verbatim_enhanced_lrc_syllables_and_leading_spaces() {
        let syllables = LyricsLine {
            start_ms: Some(1_000),
            text: "Hold onto ".to_owned(),
            words: vec![
                WordCue {
                    start_ms: 1_000,
                    text: "Hold ".to_owned(),
                },
                WordCue {
                    start_ms: 1_300,
                    text: "on".to_owned(),
                },
                WordCue {
                    start_ms: 1_600,
                    text: "to ".to_owned(),
                },
            ],
        };
        let (toks, insert_spaces) = line_word_tokens(&syllables);
        assert_eq!(toks, vec!["Hold ", "on", "to "]);
        assert!(
            !insert_spaces,
            "verbatim syllable splits must not gain synthetic spaces"
        );

        let leading_space = LyricsLine {
            start_ms: Some(2_000),
            text: "Hold onto".to_owned(),
            words: vec![
                WordCue {
                    start_ms: 2_000,
                    text: "Hold".to_owned(),
                },
                WordCue {
                    start_ms: 2_400,
                    text: " onto".to_owned(),
                },
            ],
        };
        let (toks2, insert_spaces2) = line_word_tokens(&leading_space);
        assert_eq!(toks2, vec!["Hold", " onto"]);
        assert!(!insert_spaces2, "leading-space cues must not double-space");

        let trimmed_words = LyricsLine {
            start_ms: Some(3_000),
            text: "Eternal blue machine".to_owned(),
            words: vec![
                WordCue {
                    start_ms: 3_000,
                    text: "Eternal".to_owned(),
                },
                WordCue {
                    start_ms: 3_600,
                    text: "blue".to_owned(),
                },
                WordCue {
                    start_ms: 4_200,
                    text: "machine".to_owned(),
                },
            ],
        };
        let (toks3, insert_spaces3) = line_word_tokens(&trimmed_words);
        assert_eq!(toks3, vec!["Eternal", "blue", "machine"]);
        assert!(insert_spaces3, "pre-trimmed word tokens require space gaps");
    }
}
