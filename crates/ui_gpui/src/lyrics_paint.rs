//! Zero-reshape visible-line layout pass, distance opacity hierarchy, and
//! click-to-seek timestamp resolution for `SpringLyricsElement`.

use crate::lyrics_effects::{LinePaintOpts, optical_soften_spread, paint_line_words};
use crate::lyrics_interlude::paint_interlude_dots;
pub use crate::lyrics_shape::line_word_tokens;
pub use crate::lyrics_shape::target_scroll_offset;
pub(crate) use crate::lyrics_shape::{
    lyrics_content_height, shape_lyrics_once, target_scroll_for_line,
};
#[cfg(test)]
pub(crate) use crate::lyrics_state::step_focus_levels;
pub(crate) use crate::lyrics_state::{LyricsPaintState, visible_line_band};
#[cfg(test)]
use crate::theme::{lyric_word_color_styled, lyric_word_glow_color};
use gpui::{Bounds, Hsla, Pixels, Window};
use timbre_client_core::{
    BACKGROUND_VOCAL_ALPHA, LyricsEngine, LyricsMotionPreset, seek_position_for_lyric,
    viewport_edge_alpha,
};
use timbre_client_kernel::ThemeMode;

/// Maximum vertical micro-lift applied to an illuminated word at base stage size.
pub const ACTIVE_WORD_LIFT_PX: f32 = 2.2;
const EDGE_FADE_MARGIN_PX: f32 = 76.0;

struct FramePass {
    vp_left: f32,
    vp_top: f32,
    vp_height: f32,
    vp_bottom: f32,
    font_size_px: f32,
    intro_alpha: f32,
    offset_ms: i32,
    duration_ms: u64,
    position_ms: u64,
    active_line: Option<usize>,
    clarity: f32,
    interlude_slot_h: f32,
    theme: ThemeMode,
    accent: Option<Hsla>,
    playing: bool,
    reduce_motion: bool,
    preset: LyricsMotionPreset,
    word_opts: LinePaintOpts,
}

#[expect(
    clippy::too_many_arguments,
    reason = "painting visible lyric lines requires paint state, timing, geometry, preset, and theme"
)]
pub(crate) fn paint_visible_lines(
    state: &mut LyricsPaintState,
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
    preset: LyricsMotionPreset,
    playing: bool,
    reduce_motion: bool,
    window: &mut Window,
) {
    let vp_top = crate::scale::design(bounds.origin.y);
    let vp_height = crate::scale::design(bounds.size.height);
    let vp_left = crate::scale::design(bounds.origin.x);
    let pass = FramePass {
        vp_left,
        vp_top,
        vp_height,
        vp_bottom: vp_top + vp_height,
        font_size_px,
        intro_alpha,
        offset_ms,
        duration_ms,
        position_ms,
        active_line,
        clarity: state.clarity,
        interlude_slot_h: state.interlude_slot_h,
        theme,
        accent,
        playing,
        reduce_motion,
        preset,
        word_opts: LinePaintOpts {
            vp_left,
            font_size_px,
            halo_offset: (font_size_px * 0.028).clamp(0.50, 1.05),
            theme,
            accent,
            preset,
            reduce_motion,
        },
    };
    state.targets_buf.clear();
    for line_idx in 0..state.lines.len() {
        paint_single_line(state, engine, line_idx, scroll_y, &pass, window);
    }
}

fn paint_single_line(
    state: &mut LyricsPaintState,
    engine: &LyricsEngine,
    line_idx: usize,
    scroll_y: f32,
    pass: &FramePass,
    window: &mut Window,
) {
    let Some(shaped_line) = state.lines.get(line_idx) else {
        return;
    };
    let line_scroll = if pass.preset.uses_cascade() && !pass.reduce_motion {
        state.wave.offset_for(line_idx)
    } else {
        scroll_y
    };
    maybe_paint_interlude(shaped_line.interlude_before, line_scroll, pass, window);
    let line_top = pass.vp_top + shaped_line.top_y - line_scroll;
    let line_bottom = line_top + shaped_line.height_px;
    if line_bottom < pass.vp_top || line_top > pass.vp_bottom {
        return;
    }
    let local_center = (line_top - pass.vp_top) + shaped_line.height_px * 0.5;
    let edge_alpha = viewport_edge_alpha(local_center, pass.vp_height, EDGE_FADE_MARGIN_PX);
    if edge_alpha <= 0.01 {
        return;
    }
    if let Some(start_ms) = shaped_line.start_ms {
        state.targets_buf.push((
            seek_position_for_lyric(start_ms, pass.offset_ms),
            line_top,
            line_bottom,
        ));
    }
    let glyph_alpha = (edge_alpha * pass.intro_alpha).clamp(0.0, 1.0);
    if glyph_alpha <= 0.01 {
        return;
    }
    let is_active = pass.active_line == Some(line_idx);
    let focus = state
        .focus
        .get(line_idx)
        .copied()
        .unwrap_or(if is_active { 1.0 } else { 0.0 })
        .clamp(0.0, 1.0);
    let base_alpha = line_distance_alpha_for_preset(line_idx, pass.active_line, pass.preset);
    let bg_mul = if shaped_line.is_background {
        BACKGROUND_VOCAL_ALPHA
    } else {
        1.0
    };
    let line_alpha =
        ((base_alpha + (0.82 - base_alpha).max(0.0) * pass.clarity) * bg_mul).clamp(0.0, 1.0);
    let use_soft = pass.preset.uses_optical_softness()
        && !pass.reduce_motion
        && pass.theme != ThemeMode::Light;
    let soften_spread = if use_soft && !is_active {
        optical_soften_spread(line_idx, pass.active_line) * (1.0 - pass.clarity)
    } else {
        0.0
    };
    if is_active && pass.preset.uses_word_progress() {
        engine.word_progress_into(
            line_idx,
            pass.position_ms,
            pass.offset_ms,
            pass.duration_ms,
            &mut state.word_progress_buf,
        );
    }
    paint_line_words(
        shaped_line,
        &state.word_progress_buf,
        is_active,
        focus,
        resting_line_progress(line_idx, pass.active_line),
        line_top,
        line_alpha,
        glyph_alpha,
        soften_spread,
        &pass.word_opts,
        window,
    );
}

fn maybe_paint_interlude(
    interlude: Option<(timbre_client_core::InterludeGap, f32)>,
    line_scroll: f32,
    pass: &FramePass,
    window: &mut Window,
) {
    if !pass.preset.uses_interlude_dots() {
        return;
    }
    let Some((gap, gap_top)) = interlude else {
        return;
    };
    let dot_cy = pass.vp_top + gap_top - line_scroll + pass.interlude_slot_h * 0.5;
    let dot_edge = viewport_edge_alpha(dot_cy - pass.vp_top, pass.vp_height, EDGE_FADE_MARGIN_PX);
    paint_interlude_dots(
        &gap,
        pass.position_ms,
        pass.offset_ms,
        pass.vp_left + 4.0,
        dot_cy,
        pass.font_size_px,
        (dot_edge * pass.intro_alpha).clamp(0.0, 1.0),
        pass.theme,
        pass.accent,
        pass.playing,
        pass.reduce_motion,
        window,
    );
}

fn resting_line_progress(line_idx: usize, active_line: Option<usize>) -> f32 {
    match active_line {
        Some(active) if line_idx < active => 0.30,
        Some(_) => 0.14,
        None => 0.58,
    }
}

/// Visual opacity attenuation based on role, distance from the active line,
/// and motion preset depth profile.
pub fn line_distance_alpha_for_preset(
    line_idx: usize,
    active_line: Option<usize>,
    preset: LyricsMotionPreset,
) -> f32 {
    match preset {
        LyricsMotionPreset::Spotlight => match active_line {
            Some(active) if active == line_idx => 1.0,
            Some(active) if line_idx < active && active - line_idx == 1 => 0.26,
            Some(active) if line_idx < active => 0.13,
            Some(active) if line_idx - active == 1 => 0.38,
            Some(active) if line_idx - active == 2 => 0.20,
            Some(_) => 0.12,
            None => 0.86,
        },
        LyricsMotionPreset::Minimal => match active_line {
            Some(active) if active == line_idx => 1.0,
            Some(active) if line_idx < active && active - line_idx == 1 => 0.48,
            Some(active) if line_idx < active => 0.30,
            Some(active) if line_idx - active == 1 => 0.56,
            Some(active) if line_idx - active == 2 => 0.38,
            Some(_) => 0.28,
            None => 0.86,
        },
        LyricsMotionPreset::Flow | LyricsMotionPreset::Kinetic => {
            line_distance_alpha(line_idx, active_line)
        }
    }
}

/// Visual opacity attenuation based on role and distance from the active line.
pub fn line_distance_alpha(line_idx: usize, active_line: Option<usize>) -> f32 {
    match active_line {
        Some(active) if active == line_idx => 1.0,
        Some(active) if line_idx < active && active - line_idx == 1 => 0.44,
        Some(active) if line_idx < active => 0.24,
        Some(active) if line_idx - active == 1 => 0.62,
        Some(active) if line_idx - active == 2 => 0.38,
        Some(_) => 0.24,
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
