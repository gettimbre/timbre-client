//! Word-synced lyrics timing engine and critically-damped scroll spring.

use timbre_client_kernel::{LyricsLine, LyricsTrack};

pub use crate::lyrics_offset::{
    LYRICS_OFFSET_MAX_MS, LYRICS_OFFSET_MIN_MS, LYRICS_OFFSET_STEP_MS, clamp_lyrics_offset_ms,
    effective_lyrics_position_ms, format_lyrics_offset, seek_position_for_lyric,
    step_lyrics_offset_ms,
};

/// Default scroll spring stiffness for synced lyrics tracking (`AppleWave`).
pub const DEFAULT_SPRING_STIFFNESS: f32 = 110.0;
/// Default scroll spring damping for synced lyrics tracking (`AppleWave`).
pub const DEFAULT_SPRING_DAMPING: f32 = 21.0;
/// Maximum integration step to keep spring math stable across frame stalls.
pub const MAX_SPRING_DT: f32 = 0.05;
/// Fallback display duration for the final line when track duration is shorter.
const FINAL_LINE_FALLBACK_MS: u64 = 3_500;
/// Minimum word span preventing division by zero on equal timestamps.
const MIN_WORD_SPAN_MS: u64 = 120;

/// Per-word illumination progress computed for a lyric line.
#[derive(Clone, Debug, PartialEq)]
pub struct WordProgress {
    /// Display word or fragment text.
    pub text: String,
    /// Word start timestamp in milliseconds.
    pub start_ms: u64,
    /// Word end timestamp in milliseconds.
    pub end_ms: u64,
    /// Illumination fraction in `0.0..=1.0`.
    pub progress: f32,
}

/// Active lyrics engine supporting Enhanced LRC word cues and plain synced LRC.
#[derive(Clone, Debug)]
pub struct LyricsEngine {
    track: LyricsTrack,
    /// `(start_ms, original_line_index)` sorted ascending by `start_ms`.
    timed: Vec<(u64, usize)>,
}

impl LyricsEngine {
    /// Build an indexed lyrics engine for `track`.
    pub fn new(track: LyricsTrack) -> Self {
        let mut timed: Vec<(u64, usize)> = track
            .lines
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| line.start_ms.map(|start| (start, idx)))
            .collect();
        timed.sort_by_key(|&(start_ms, idx)| (start_ms, idx));
        Self { track, timed }
    }

    /// Borrow the underlying lyrics track.
    pub fn track(&self) -> &LyricsTrack {
        &self.track
    }

    /// Number of lines in the lyrics track.
    pub fn line_count(&self) -> usize {
        self.track.lines.len()
    }

    /// Return the active line index at `position_ms` via `O(log N)` binary search.
    pub fn active_line(&self, position_ms: u64) -> Option<usize> {
        if !self.track.synced || self.timed.is_empty() {
            return None;
        }
        let pos = self
            .timed
            .partition_point(|&(start_ms, _)| start_ms <= position_ms);
        if pos == 0 {
            None
        } else {
            self.timed.get(pos - 1).map(|&(_, line_idx)| line_idx)
        }
    }

    /// Return the active line index after applying a signed timing `offset_ms`.
    pub fn active_line_with_offset(&self, position_ms: u64, offset_ms: i32) -> Option<usize> {
        let effective_ms = effective_lyrics_position_ms(position_ms, offset_ms)?;
        self.active_line(effective_ms)
    }

    /// Return `(start_ms, end_ms)` display window for `line_idx`.
    pub fn line_window(&self, line_idx: usize, track_duration_ms: u64) -> Option<(u64, u64)> {
        let line = self.track.lines.get(line_idx)?;
        let start_ms = line.start_ms?;
        let next_start = self
            .timed
            .iter()
            .find(|&&(ms, _)| ms > start_ms)
            .map(|&(ms, _)| ms);
        let end_ms = match next_start {
            Some(next) if next > start_ms => next,
            _ if track_duration_ms > start_ms => track_duration_ms,
            _ => start_ms.saturating_add(FINAL_LINE_FALLBACK_MS),
        };
        Some((start_ms, end_ms))
    }

    /// Normalized progress (`0.0..=1.0`) across a synced line.
    pub fn line_progress(&self, line_idx: usize, position_ms: u64, track_duration_ms: u64) -> f32 {
        let Some((start_ms, end_ms)) = self.line_window(line_idx, track_duration_ms) else {
            return 0.0;
        };
        fraction_in_window(position_ms, start_ms, end_ms)
    }

    /// Normalized progress (`0.0..=1.0`) across a synced line with signed `offset_ms`.
    pub fn line_progress_with_offset(
        &self,
        line_idx: usize,
        position_ms: u64,
        offset_ms: i32,
        track_duration_ms: u64,
    ) -> f32 {
        let Some(effective_ms) = effective_lyrics_position_ms(position_ms, offset_ms) else {
            return 0.0;
        };
        self.line_progress(line_idx, effective_ms, track_duration_ms)
    }

    /// Compute per-word illumination progress for `line_idx`.
    ///
    /// Uses exact [`timbre_client_kernel::WordCue`] timestamps when present
    /// (including leading untagged text emitted at `line.start_ms`), and falls
    /// back to smooth evenly distributed word timing for plain synced LRC.
    pub fn word_progress(
        &self,
        line_idx: usize,
        position_ms: u64,
        track_duration_ms: u64,
    ) -> Vec<WordProgress> {
        let Some(line) = self.track.lines.get(line_idx) else {
            return Vec::new();
        };
        let Some((line_start, line_end)) = self.line_window(line_idx, track_duration_ms) else {
            return plain_words_static(line);
        };
        if !line.words.is_empty() {
            return enhanced_word_progress(line, line_end, position_ms);
        }
        plain_synced_word_progress(line, line_start, line_end, position_ms)
    }

    /// Compute per-word illumination progress for `line_idx` with signed `offset_ms`.
    pub fn word_progress_with_offset(
        &self,
        line_idx: usize,
        position_ms: u64,
        offset_ms: i32,
        track_duration_ms: u64,
    ) -> Vec<WordProgress> {
        let effective_ms = effective_lyrics_position_ms(position_ms, offset_ms).unwrap_or(0);
        self.word_progress(line_idx, effective_ms, track_duration_ms)
    }

    /// Fill `out` with per-word illumination progress fractions (`0.0..=1.0`)
    /// without allocating during animation frames.
    pub fn word_progress_into(
        &self,
        line_idx: usize,
        position_ms: u64,
        offset_ms: i32,
        track_duration_ms: u64,
        out: &mut Vec<f32>,
    ) {
        out.clear();
        let Some(line) = self.track.lines.get(line_idx) else {
            return;
        };
        let Some((line_start, line_end)) = self.line_window(line_idx, track_duration_ms) else {
            out.resize(line.text.split_whitespace().count(), 0.0);
            return;
        };
        let effective_ms = effective_lyrics_position_ms(position_ms, offset_ms).unwrap_or(0);
        if !line.words.is_empty() {
            out.reserve(line.words.len());
            for (idx, cue) in line.words.iter().enumerate() {
                let raw_end = line.words.get(idx + 1).map_or(line_end, |n| n.start_ms);
                let end_ms = raw_end.max(cue.start_ms.saturating_add(MIN_WORD_SPAN_MS));
                out.push(fraction_in_window(effective_ms, cue.start_ms, end_ms));
            }
            return;
        }
        let count_usize = line.text.split_whitespace().count();
        if count_usize == 0 {
            return;
        }
        let count = u64::try_from(count_usize).unwrap_or(1);
        let span = line_end.saturating_sub(line_start).max(MIN_WORD_SPAN_MS);
        out.reserve(count_usize);
        for idx in 0..count_usize {
            let i = u64::try_from(idx).unwrap_or(0);
            let w_start = line_start.saturating_add((span * i) / count);
            let w_end = line_start
                .saturating_add((span * (i + 1)) / count)
                .max(w_start.saturating_add(MIN_WORD_SPAN_MS));
            out.push(fraction_in_window(effective_ms, w_start, w_end));
        }
    }
}

fn enhanced_word_progress(line: &LyricsLine, line_end: u64, position_ms: u64) -> Vec<WordProgress> {
    let mut out = Vec::with_capacity(line.words.len());
    for (idx, cue) in line.words.iter().enumerate() {
        let next_start = line.words.get(idx + 1).map(|next| next.start_ms);
        let raw_end = next_start.unwrap_or(line_end);
        let end_ms = raw_end.max(cue.start_ms.saturating_add(MIN_WORD_SPAN_MS));
        out.push(WordProgress {
            text: cue.text.clone(),
            start_ms: cue.start_ms,
            end_ms,
            progress: fraction_in_window(position_ms, cue.start_ms, end_ms),
        });
    }
    out
}

fn plain_synced_word_progress(
    line: &LyricsLine,
    line_start: u64,
    line_end: u64,
    position_ms: u64,
) -> Vec<WordProgress> {
    let tokens: Vec<&str> = line.text.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let count = u64::try_from(tokens.len()).unwrap_or(1);
    let span = line_end.saturating_sub(line_start).max(MIN_WORD_SPAN_MS);
    let mut out = Vec::with_capacity(tokens.len());
    for (idx, token) in tokens.into_iter().enumerate() {
        let i = u64::try_from(idx).unwrap_or(0);
        let w_start = line_start.saturating_add((span * i) / count);
        let w_end = line_start
            .saturating_add((span * (i + 1)) / count)
            .max(w_start.saturating_add(MIN_WORD_SPAN_MS));
        out.push(WordProgress {
            text: token.to_owned(),
            start_ms: w_start,
            end_ms: w_end,
            progress: fraction_in_window(position_ms, w_start, w_end),
        });
    }
    out
}

fn plain_words_static(line: &LyricsLine) -> Vec<WordProgress> {
    line.text
        .split_whitespace()
        .map(|token| WordProgress {
            text: token.to_owned(),
            start_ms: 0,
            end_ms: 0,
            progress: 0.0,
        })
        .collect()
}

fn fraction_in_window(position_ms: u64, start_ms: u64, end_ms: u64) -> f32 {
    if position_ms <= start_ms {
        return 0.0;
    }
    if position_ms >= end_ms {
        return 1.0;
    }
    let span = end_ms.saturating_sub(start_ms).max(1);
    let elapsed = position_ms.saturating_sub(start_ms);
    let ratio = (u128::from(elapsed) * 1_000_000) / u128::from(span);
    let scaled = u32::try_from(ratio).unwrap_or(1_000_000);
    #[expect(
        clippy::cast_precision_loss,
        reason = "scaled is clamped to 0..=1_000_000 which is exact in f32"
    )]
    let value = (scaled as f32) / 1_000_000.0;
    value.clamp(0.0, 1.0)
}

/// Critically-damped 1D scroll spring (`stiffness = 36.0`, `damping = 12.2`).
#[derive(Clone, Copy, Debug)]
pub struct SpringScroll {
    position: f32,
    velocity: f32,
    stiffness: f32,
    damping: f32,
}

impl Default for SpringScroll {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl SpringScroll {
    /// Construct a spring resting at `initial` with the default tuning parameters.
    pub const fn new(initial: f32) -> Self {
        Self::new_with_params(initial, DEFAULT_SPRING_STIFFNESS, DEFAULT_SPRING_DAMPING)
    }

    /// Construct a spring resting at `initial` with custom stiffness and damping.
    pub const fn new_with_params(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            position: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    /// Update stiffness and damping in place without disturbing live motion.
    pub fn set_tuning(&mut self, stiffness: f32, damping: f32) {
        if stiffness.is_finite() && stiffness > 0.0 {
            self.stiffness = stiffness;
        }
        if damping.is_finite() && damping >= 0.0 {
            self.damping = damping;
        }
    }

    /// Clamp position to `pos` while keeping velocity bounded (used by cascade guards).
    pub fn snap_pos_keep_vel(&mut self, pos: f32) {
        if pos.is_finite() {
            self.position = pos;
            self.velocity = self.velocity.clamp(-200.0, 200.0);
        }
    }

    /// Current scroll position.
    pub const fn position(self) -> f32 {
        self.position
    }

    /// Current scroll velocity.
    pub const fn velocity(self) -> f32 {
        self.velocity
    }

    /// Jump directly to `target` with zero velocity (used on track load / reopen).
    pub fn snap(&mut self, target: f32) {
        if target.is_finite() {
            self.position = target;
            self.velocity = 0.0;
        }
    }

    /// Integrate one animation step with `dt_secs` clamped to `<= 0.05s`.
    pub fn step(&mut self, target: f32, dt_secs: f32) -> f32 {
        if !target.is_finite() || !dt_secs.is_finite() || dt_secs <= 0.0 {
            return self.position;
        }
        let dt = dt_secs.min(MAX_SPRING_DT);
        let accel = (target - self.position) * self.stiffness - self.velocity * self.damping;
        self.velocity += accel * dt;
        self.position += self.velocity * dt;
        if (target - self.position).abs() < 0.05 && self.velocity.abs() < 0.05 {
            self.position = target;
            self.velocity = 0.0;
        }
        self.position
    }
}

/// Smoothstep viewport edge attenuation (`0.0..=1.0`) for top and bottom edges.
pub fn viewport_edge_alpha(y_center: f32, viewport_height: f32, edge_margin: f32) -> f32 {
    if !y_center.is_finite()
        || !viewport_height.is_finite()
        || !edge_margin.is_finite()
        || viewport_height <= 0.0
    {
        return 0.0;
    }
    if y_center <= 0.0 || y_center >= viewport_height {
        return 0.0;
    }
    let margin = edge_margin.max(1.0).min(viewport_height * 0.5);
    let top_t = (y_center / margin).clamp(0.0, 1.0);
    let bottom_t = ((viewport_height - y_center) / margin).clamp(0.0, 1.0);
    let edge = top_t.min(bottom_t);
    edge * edge * (3.0 - 2.0 * edge)
}

#[cfg(test)]
#[path = "lyrics_tests.rs"]
mod tests;
