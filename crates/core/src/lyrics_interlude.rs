//! Instrumental gap detection, marker suppression, and breathing dot states
//! for synced lyrics playback.

use crate::lyrics::LyricsEngine;
use std::f32::consts::PI;

/// Minimum pause duration in milliseconds before showing interlude dots.
pub const INTERLUDE_MIN_GAP_MS: u64 = 4_500;
/// Fade-out duration before the next vocal line enters.
pub const INTERLUDE_EXIT_FADE_MS: u64 = 350;
/// Breathing modulation frequency while audio is playing.
pub const INTERLUDE_BREATH_HZ: f32 = 0.65;

const ENHANCED_TAIL_MS: u64 = 1_000;
const PLAIN_LINE_ESTIMATE_MS: u64 = 3_000;

/// Detected instrumental gap before a synced lyric line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterludeGap {
    /// Lyric line index immediately following this pause (`0` for intro).
    pub before_line: usize,
    /// Pause start timestamp in milliseconds.
    pub start_ms: u64,
    /// Pause end timestamp in milliseconds (start of `before_line`).
    pub end_ms: u64,
}

/// Computed per-dot state for rendering breathing interlude dots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InterludeDot {
    /// Normalized fill opacity (`0.0..=1.0`).
    pub alpha: f32,
    /// Radius scale factor (`~0.88..=1.08`).
    pub scale: f32,
    /// Vertical breathing rise in design pixels.
    pub y_offset_px: f32,
    /// Soft glow strength (`0.0..=1.0`).
    pub glow: f32,
}

/// Detect whether a lyric line is already an instrumental marker or symbol
/// (music notes, dots, ellipses, or bracketed tags like `[Instrumental]`).
///
/// Synthetic interlude dots are suppressed adjacent to these lines so the UI
/// never renders two instrumental indicators stacked together.
pub fn is_instrumental_marker(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_symbol_only_marker(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "instrumental" | "interlude") {
        return true;
    }
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .or_else(|| {
            trimmed
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
        });
    let Some(raw_inner) = inner.map(str::trim) else {
        return false;
    };
    if raw_inner.is_empty() {
        return false;
    }
    if is_symbol_only_marker(raw_inner) {
        return true;
    }
    let tag = raw_inner.to_ascii_lowercase();
    matches!(
        tag.as_str(),
        "instrumental"
            | "instrumental break"
            | "interlude"
            | "music"
            | "solo"
            | "guitar solo"
            | "piano solo"
            | "drum solo"
            | "bass solo"
            | "synth solo"
            | "violin solo"
            | "sax solo"
            | "saxophone solo"
            | "break"
    )
}

fn is_symbol_only_marker(text: &str) -> bool {
    let mut saw_symbol = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if is_instrumental_symbol(ch) {
            saw_symbol = true;
        } else {
            return false;
        }
    }
    saw_symbol
}

fn is_instrumental_symbol(ch: char) -> bool {
    matches!(
        ch,
        '♪' | '♫'
            | '♩'
            | '♬'
            | '♭'
            | '♮'
            | '♯'
            | '🎵'
            | '🎶'
            | '🎼'
            | '.'
            | '…'
            | '•'
            | '·'
            | '–'
            | '—'
            | '-'
            | '*'
            | '~'
    )
}

/// Detect intro and mid-track instrumental gaps `>= 4_500 ms`, suppressing
/// synthetic dots whenever the preceding or following lyric line is already
/// an instrumental symbol or tag.
pub fn detect_interludes(engine: &LyricsEngine) -> Vec<InterludeGap> {
    let track = engine.track();
    if !track.synced || track.lines.is_empty() {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    let mut prev_end: Option<u64> = None;
    let mut prev_is_instrumental = false;
    for (idx, line) in track.lines.iter().enumerate() {
        let Some(start_ms) = line.start_ms else {
            continue;
        };
        let cur_is_instrumental = is_instrumental_marker(&line.text);
        let gap_start = prev_end.unwrap_or(0);
        if start_ms.saturating_sub(gap_start) >= INTERLUDE_MIN_GAP_MS
            && !prev_is_instrumental
            && !cur_is_instrumental
        {
            gaps.push(InterludeGap {
                before_line: idx,
                start_ms: gap_start,
                end_ms: start_ms,
            });
        }
        let est_end = line.words.last().map_or_else(
            || start_ms.saturating_add(PLAIN_LINE_ESTIMATE_MS),
            |last| last.start_ms.saturating_add(ENHANCED_TAIL_MS),
        );
        prev_end = Some(est_end);
        prev_is_instrumental = cur_is_instrumental;
    }
    gaps
}

/// Compute visual state of the 3 interlude breathing dots at `position_ms`.
pub fn interlude_dot_states(
    gap: &InterludeGap,
    position_ms: u64,
    playing: bool,
    reduce_motion: bool,
) -> Option<[InterludeDot; 3]> {
    if gap.end_ms <= gap.start_ms || position_ms < gap.start_ms || position_ms >= gap.end_ms {
        return None;
    }
    let span = gap.end_ms.saturating_sub(gap.start_ms).max(1);
    let elapsed = position_ms.saturating_sub(gap.start_ms);
    let remaining = gap.end_ms.saturating_sub(position_ms);
    let exit_fade = if remaining < INTERLUDE_EXIT_FADE_MS {
        ms_ratio(remaining, INTERLUDE_EXIT_FADE_MS)
    } else {
        1.0
    };
    let progress = ms_ratio(elapsed, span);
    #[expect(
        clippy::cast_precision_loss,
        reason = "elapsed modulo 100s fits cleanly in f32 mantissa for breath phase"
    )]
    let elapsed_secs = (elapsed % 100_000) as f32 / 1_000.0;
    let breath_active = playing && !reduce_motion;

    let mut dots = [InterludeDot {
        alpha: 0.0,
        scale: 0.9,
        y_offset_px: 0.0,
        glow: 0.0,
    }; 3];
    for (i, dot) in dots.iter_mut().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "dot index is strictly in 0..3")]
        let idx_f = i as f32;
        let seg_start = idx_f / 3.0;
        let fill = ((progress - seg_start) * 3.0).clamp(0.0, 1.0);
        let phase = 2.0 * PI * INTERLUDE_BREATH_HZ * elapsed_secs - idx_f * 0.65;
        let breath = if breath_active { phase.sin() } else { 0.0 };
        let alpha = ((0.24 + 0.72 * fill + 0.08 * breath) * exit_fade).clamp(0.0, 1.0);
        *dot = InterludeDot {
            alpha,
            scale: 0.90 + 0.16 * fill,
            y_offset_px: -0.6 * breath * exit_fade,
            glow: (fill * exit_fade).clamp(0.0, 1.0),
        };
    }
    Some(dots)
}

fn ms_ratio(num: u64, den: u64) -> f32 {
    let ratio = (u128::from(num) * 1_000_000) / u128::from(den.max(1));
    let scaled = u32::try_from(ratio).unwrap_or(1_000_000);
    #[expect(
        clippy::cast_precision_loss,
        reason = "scaled is bounded to 0..=1_000_000 which is exact in f32"
    )]
    let value = (scaled as f32) / 1_000_000.0;
    value.clamp(0.0, 1.0)
}
