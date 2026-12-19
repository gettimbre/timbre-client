//! Pre-shaping helpers for `SpringLyricsElement`.
//!
//! Synced lyrics pre-shape every word once in both `Spectral` Regular (resting)
//! and `SemiBold` (active), anchored to `SemiBold` advance metrics so lines never
//! wrap or jitter when the active line changes. Plain lyrics shape once in
//! `Spectral` Medium for steady booklet readability.

use crate::lyrics_font::lyrics_font;
use crate::scale::px;
use gpui::{Font, FontWeight, Hsla, ShapedLine, SharedString, TextRun, Window};
use timbre_client_core::{
    BACKGROUND_VOCAL_SCALE, InterludeGap, LyricsEngine, detect_interludes, is_background_vocal_line,
};
use timbre_client_kernel::LyricsLine;

const VIEWPORT_FOCUS_FRACTION: f32 = 0.36;

pub(crate) struct ShapedWord {
    pub(crate) resting: ShapedLine,
    pub(crate) active: Option<ShapedLine>,
    pub(crate) x_offset: f32,
    pub(crate) resting_x_shift: f32,
    pub(crate) y_offset: f32,
    pub(crate) width_px: f32,
}

pub(crate) struct ShapedLyricLine {
    pub(crate) start_ms: Option<u64>,
    pub(crate) top_y: f32,
    pub(crate) height_px: f32,
    pub(crate) row_height_px: f32,
    pub(crate) max_width_px: f32,
    pub(crate) max_ascent: f32,
    pub(crate) max_descent: f32,
    pub(crate) is_background: bool,
    pub(crate) interlude_before: Option<(InterludeGap, f32)>,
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

fn make_text_run(len: usize, font: &Font) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color: Hsla::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Pre-shape every word of `engine` once per track load, font size, or width
/// change, wrapping long lines into visual sub-rows inside `max_width_px`.
pub(crate) fn shape_lyrics_once(
    engine: &LyricsEngine,
    font_size_px: f32,
    line_height_px: f32,
    max_width_px: f32,
    window: &Window,
) -> Vec<ShapedLyricLine> {
    let synced = engine.track().synced;
    let resting_font = lyrics_font(if synced {
        FontWeight::NORMAL
    } else {
        FontWeight::MEDIUM
    });
    let active_font = synced.then(|| lyrics_font(FontWeight::SEMIBOLD));
    let layout_font = active_font.as_ref().unwrap_or(&resting_font);
    let wrap_limit = if max_width_px.is_finite() && max_width_px > 48.0 {
        max_width_px
    } else {
        f32::INFINITY
    };
    let interludes = detect_interludes(engine);
    let interlude_slot_h = (line_height_px * 0.85).clamp(28.0, 46.0);

    let mut shaped_lines = Vec::with_capacity(engine.line_count());
    let mut total_y = 0.0_f32;
    for (line_idx, line) in engine.track().lines.iter().enumerate() {
        let interlude_before = interludes
            .iter()
            .find(|g| g.before_line == line_idx)
            .copied()
            .map(|gap| {
                let top = total_y;
                total_y += interlude_slot_h;
                (gap, top)
            });
        let is_background = synced && is_background_vocal_line(&line.text);
        let shaped = shape_single_line(
            line,
            total_y,
            interlude_before,
            is_background,
            &resting_font,
            active_font.as_ref(),
            layout_font,
            font_size_px,
            line_height_px,
            wrap_limit,
            window,
        );
        total_y += shaped.height_px;
        shaped_lines.push(shaped);
    }
    shaped_lines
}

#[expect(
    clippy::too_many_arguments,
    reason = "single-line shaper wraps pre-shaped resting/active word runs into sub-rows"
)]
fn shape_single_line(
    line: &LyricsLine,
    top_y: f32,
    interlude_before: Option<(InterludeGap, f32)>,
    is_background: bool,
    resting_font: &Font,
    active_font: Option<&Font>,
    layout_font: &Font,
    font_size_px: f32,
    line_height_px: f32,
    wrap_limit: f32,
    window: &Window,
) -> ShapedLyricLine {
    let eff_font_size = if is_background {
        (font_size_px * BACKGROUND_VOCAL_SCALE).max(11.0)
    } else {
        font_size_px
    };
    let eff_lh = if is_background {
        (line_height_px * BACKGROUND_VOCAL_SCALE).max(eff_font_size * 1.25)
    } else {
        line_height_px
    };
    let font_size = px(eff_font_size);
    let space_width = crate::scale::design(
        window
            .text_system()
            .shape_line(
                SharedString::new_static(" "),
                font_size,
                &[make_text_run(1, layout_font)],
                None,
            )
            .width,
    );
    let sub_row_h = (eff_font_size * 1.28).clamp(16.0, eff_lh);
    let line_gap = if is_background {
        ((line_height_px - sub_row_h) * 0.45).max(4.0)
    } else {
        (eff_lh - sub_row_h).max(6.0)
    };
    let (tokens, insert_spaces) = line_word_tokens(line);
    let mut cursor_x = 0.0_f32;
    let mut cursor_y = 0.0_f32;
    let mut line_max_w = 0.0_f32;
    let mut max_ascent = 0.0_f32;
    let mut max_descent = 0.0_f32;
    let mut shaped_words = Vec::with_capacity(tokens.len());

    for (idx, token) in tokens.iter().enumerate() {
        let text = SharedString::from((*token).to_owned());
        let resting = window.text_system().shape_line(
            text.clone(),
            font_size,
            &[make_text_run(text.len(), resting_font)],
            None,
        );
        let active = active_font.map(|font| {
            window.text_system().shape_line(
                text.clone(),
                font_size,
                &[make_text_run(text.len(), font)],
                None,
            )
        });
        let primary = active.as_ref().unwrap_or(&resting);
        let layout_width = crate::scale::design(primary.width);
        let resting_width = crate::scale::design(resting.width);
        max_ascent = max_ascent
            .max(crate::scale::design(resting.ascent))
            .max(crate::scale::design(primary.ascent));
        max_descent = max_descent
            .max(crate::scale::design(resting.descent))
            .max(crate::scale::design(primary.descent));
        if cursor_x > 0.0 && cursor_x + layout_width > wrap_limit {
            cursor_x = 0.0;
            cursor_y += sub_row_h;
        }
        shaped_words.push(ShapedWord {
            resting,
            active,
            x_offset: cursor_x,
            resting_x_shift: (layout_width - resting_width) * 0.5,
            y_offset: cursor_y,
            width_px: layout_width,
        });
        cursor_x += layout_width;
        line_max_w = line_max_w.max(cursor_x);
        if insert_spaces && idx + 1 < tokens.len() {
            cursor_x += space_width;
        }
    }
    ShapedLyricLine {
        start_ms: line.start_ms,
        top_y,
        height_px: (cursor_y + sub_row_h + line_gap).max(eff_lh),
        row_height_px: sub_row_h,
        max_width_px: line_max_w,
        max_ascent,
        max_descent,
        is_background,
        interlude_before,
        words: shaped_words,
    }
}

/// Total vertical content height across all wrapped lyric lines.
pub(crate) fn lyrics_content_height(shaped_lines: &[ShapedLyricLine]) -> f32 {
    shaped_lines
        .last()
        .map_or(0.0, |line| line.top_y + line.height_px)
}

/// Target vertical scroll offset keeping `active_line` centered around 36% of
/// the viewport height.
pub fn target_scroll_offset(active_line: usize, line_height_px: f32, viewport_height: f32) -> f32 {
    let row = f32::from(u16::try_from(active_line).unwrap_or(u16::MAX));
    row * line_height_px - viewport_height * VIEWPORT_FOCUS_FRACTION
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
