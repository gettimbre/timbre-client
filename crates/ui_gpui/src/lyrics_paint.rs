//! Zero-reshape dual-weight glyph painting and focus easing helpers for
//! `SpringLyricsElement`.

use crate::frame_clock::RepaintSlot;
use crate::lyrics_input::ManualScrollState;
pub use crate::lyrics_shape::line_word_tokens;
pub use crate::lyrics_shape::target_scroll_offset;
pub(crate) use crate::lyrics_shape::{
    ShapedLyricLine, ShapedWord, lyrics_content_height, shape_lyrics_once, target_scroll_for_line,
};
use crate::scale::px;
use crate::theme::{lyric_word_color, lyric_word_glow_color};
use gpui::{Bounds, Hsla, Pixels, ShapedLine, Window, point};
use std::sync::Arc;
use std::time::Instant;
use timbre_client_core::{
    LyricsEngine, SpringScroll, seek_position_for_lyric, viewport_edge_alpha,
};
use timbre_client_kernel::ThemeMode;

pub(crate) struct LyricsPaintState {
    pub(crate) track_id: Option<u64>,
    pub(crate) engine: Option<Arc<LyricsEngine>>,
    pub(crate) font_size_bits: u32,
    pub(crate) last_width: f32,
    pub(crate) last_offset_ms: i32,
    pub(crate) lines: Vec<ShapedLyricLine>,
    pub(crate) focus: Vec<f32>,
    pub(crate) spring: SpringScroll,
    pub(crate) last_frame: Option<Instant>,
    pub(crate) manual: Arc<ManualScrollState>,
    pub(crate) repaint_slot: RepaintSlot,
}

impl LyricsPaintState {
    pub(crate) fn empty() -> Self {
        Self {
            track_id: None,
            engine: None,
            font_size_bits: 0,
            last_width: 0.0,
            last_offset_ms: 0,
            lines: Vec::new(),
            focus: Vec::new(),
            spring: SpringScroll::new(0.0),
            last_frame: None,
            manual: Arc::new(ManualScrollState::new()),
            repaint_slot: RepaintSlot::default(),
        }
    }

    pub(crate) fn step_motion(
        &mut self,
        target_scroll: f32,
        active_line: Option<usize>,
        reduce_motion: bool,
        now: Instant,
    ) -> (f32, bool) {
        let dt_secs = self.last_frame.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        let snap_anim = self.last_frame.is_none() || reduce_motion;
        let scroll_y = if snap_anim {
            self.spring.snap(target_scroll);
            self.spring.position()
        } else {
            self.spring.step(target_scroll, dt_secs)
        };
        let focus_moving = step_focus_levels(
            &mut self.focus,
            self.lines.len(),
            active_line,
            dt_secs,
            snap_anim,
        );
        self.last_frame = Some(now);
        (scroll_y, focus_moving)
    }
}

/// Maximum vertical micro-lift applied to an illuminated word at base stage size.
pub const ACTIVE_WORD_LIFT_PX: f32 = 2.2;
const EDGE_FADE_MARGIN_PX: f32 = 76.0;
const FOCUS_SETTLE_RATE: f32 = 14.0;
const HALO_DIAGONALS: &[(f32, f32)] = &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];

/// Smoothly ease per-line optical weight focus toward `active_line`.
/// Returns `true` while any line is still transitioning.
pub(crate) fn step_focus_levels(
    focus: &mut Vec<f32>,
    line_count: usize,
    active_line: Option<usize>,
    dt_secs: f32,
    snap: bool,
) -> bool {
    if focus.len() != line_count {
        focus.resize(line_count, 0.0);
        for (idx, slot) in focus.iter_mut().enumerate() {
            *slot = if active_line == Some(idx) { 1.0 } else { 0.0 };
        }
        return false;
    }
    if snap {
        for (idx, slot) in focus.iter_mut().enumerate() {
            *slot = if active_line == Some(idx) { 1.0 } else { 0.0 };
        }
        return false;
    }
    let alpha = 1.0 - (-dt_secs.clamp(0.0, 0.05) * FOCUS_SETTLE_RATE).exp();
    let mut moving = false;
    for (idx, slot) in focus.iter_mut().enumerate() {
        let target = if active_line == Some(idx) { 1.0 } else { 0.0 };
        let diff = target - *slot;
        if diff.abs() < 0.008 {
            *slot = target;
        } else {
            *slot += diff * alpha;
            moving = true;
        }
    }
    moving
}

#[expect(
    clippy::too_many_arguments,
    reason = "painting visible lyric lines requires viewport geometry, timing, focus levels, and theme directly"
)]
pub(crate) fn paint_visible_lines(
    shaped_lines: &[ShapedLyricLine],
    focus_levels: &[f32],
    engine: &LyricsEngine,
    position_ms: u64,
    offset_ms: i32,
    duration_ms: u64,
    active_line: Option<usize>,
    bounds: Bounds<Pixels>,
    scroll_y: f32,
    font_size_px: f32,
    intro_alpha: f32,
    theme: ThemeMode,
    accent: Option<Hsla>,
    targets: &mut Vec<(u64, f32, f32)>,
    window: &mut Window,
) {
    let vp_left = crate::scale::design(bounds.origin.x);
    let vp_top = crate::scale::design(bounds.origin.y);
    let vp_height = crate::scale::design(bounds.size.height);
    let vp_bottom = vp_top + vp_height;
    let lift_scale = (font_size_px * 0.085).clamp(1.4, 3.0);
    let halo_offset = (font_size_px * 0.030).clamp(0.55, 1.15);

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
        let focus = focus_levels
            .get(line_idx)
            .copied()
            .unwrap_or(if is_active { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        let line_alpha = line_distance_alpha(line_idx, active_line);
        let active_words = is_active.then(|| {
            engine.word_progress_with_offset(line_idx, position_ms, offset_ms, duration_ms)
        });
        let rest_progress = resting_line_progress(line_idx, active_line);
        let padding_top =
            (shaped_line.row_height_px - shaped_line.max_ascent - shaped_line.max_descent) * 0.5;
        let uniform_baseline = padding_top + shaped_line.max_ascent;

        for (word_idx, word) in shaped_line.words.iter().enumerate() {
            let progress = match &active_words {
                Some(words) => words.get(word_idx).map_or(0.0, |w| w.progress),
                None => rest_progress,
            };
            let lift = if is_active {
                -lift_scale * progress * focus
            } else {
                0.0
            };
            let color = lyric_word_color(theme, progress, line_alpha, glyph_alpha);
            let glow = is_active
                .then(|| lyric_word_glow_color(theme, accent, progress * focus, glyph_alpha))
                .flatten();
            paint_word_blended(
                word,
                vp_left + word.x_offset,
                line_top + word.y_offset + uniform_baseline + lift,
                focus,
                color,
                glow,
                halo_offset,
                window,
            );
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "blends cached resting and active glyphs with optional dark-mode optical halo"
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
        // Compensate alpha during overlap so mid-transition weight crossfade
        // never flashes denser than either endpoint.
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

fn resting_line_progress(line_idx: usize, active_line: Option<usize>) -> f32 {
    match active_line {
        Some(active) if line_idx < active => 0.30,
        Some(_) => 0.14,
        None => 0.58,
    }
}

/// Visual opacity attenuation based on role and distance from the active line.
///
/// Past lines recede softer than upcoming lines so the active line reads as
/// the clear focal anchor while upcoming phrasing invites the eye ahead.
pub fn line_distance_alpha(line_idx: usize, active_line: Option<usize>) -> f32 {
    match active_line {
        Some(active) if active == line_idx => 1.0,
        Some(active) if line_idx < active && active - line_idx == 1 => 0.44,
        Some(active) if line_idx < active => 0.27,
        Some(active) if line_idx - active == 1 => 0.58,
        Some(_) => 0.34,
        None => 0.86,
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
#[path = "lyrics_paint_tests.rs"]
mod tests;
