//! Apple Music-inspired lyrics motion presets, lift-and-settle envelope,
//! interlude breathing dots, clarity reveal easing, and playhead smoothing.

use crate::lyrics::{LyricsEngine, MAX_SPRING_DT};
use std::f32::consts::PI;

pub use crate::lyrics_cascade::{
    CASCADE_MAX_RANK, CASCADE_STAGGER_SECS, CascadeWave, DelayedSpring, SEEK_JUMP_LINE_FACTOR,
};

/// Critically damped scroll spring stiffness for `AppleWave` (`zeta = 1.001`).
pub const APPLE_SPRING_STIFFNESS: f32 = 110.0;
/// Critically damped scroll spring damping for `AppleWave` (`t98 = 575 ms`).
pub const APPLE_SPRING_DAMPING: f32 = 21.0;
/// Critically damped scroll spring stiffness for `Gentle` (`zeta = 1.000`).
pub const GENTLE_SPRING_STIFFNESS: f32 = 81.0;
/// Critically damped scroll spring damping for `Gentle` (`t98 = 667 ms`).
pub const GENTLE_SPRING_DAMPING: f32 = 18.0;
/// Critically damped scroll spring stiffness for `Minimal` (`zeta = 1.000`).
pub const MINIMAL_SPRING_STIFFNESS: f32 = 144.0;
/// Critically damped scroll spring damping for `Minimal` (`t98 = 500 ms`).
pub const MINIMAL_SPRING_DAMPING: f32 = 24.0;

/// Minimum pause duration in milliseconds before showing interlude dots.
pub const INTERLUDE_MIN_GAP_MS: u64 = 4_500;
/// Fade-out duration before the next vocal line enters.
pub const INTERLUDE_EXIT_FADE_MS: u64 = 350;
/// Breathing modulation frequency while audio is playing.
pub const INTERLUDE_BREATH_HZ: f32 = 0.65;

/// Ease-out clarity reveal duration when hovering or manually scrolling.
pub const CLARITY_REVEAL_SECS: f32 = 0.150;
/// Ease-out re-soften duration when leaving hover or resuming auto-follow.
pub const CLARITY_SETTLE_SECS: f32 = 0.280;

/// Static font-size multiplier for conservative parenthetical backing vocals.
pub const BACKGROUND_VOCAL_SCALE: f32 = 0.78;
/// Opacity multiplier for detected backing-vocal lines.
pub const BACKGROUND_VOCAL_ALPHA: f32 = 0.72;

const MAX_PLAYHEAD_EXTRAP_MS: u64 = 60;
const ENHANCED_TAIL_MS: u64 = 1_000;
const PLAIN_LINE_ESTIMATE_MS: u64 = 3_000;

/// User-selectable choreography profile for synced lyrics rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LyricsMotionPreset {
    /// Full Apple Music choreography: cascade, Aura bloom, sweep, dots, depth.
    #[default]
    AppleWave,
    /// Calm spring scroll, subtle highlight, and Aura bloom without cascade or sweep.
    Gentle,
    /// Clean crisp focus transition with no extra motion effects.
    Minimal,
}

impl LyricsMotionPreset {
    /// All presets in UI order.
    pub const ALL: [Self; 3] = [Self::AppleWave, Self::Gentle, Self::Minimal];

    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppleWave => "wave",
            Self::Gentle => "gentle",
            Self::Minimal => "minimal",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::AppleWave => "Apple Wave",
            Self::Gentle => "Gentle",
            Self::Minimal => "Minimal",
        }
    }

    /// Concise summary shown beside the live preview in Settings.
    pub const fn description(self) -> &'static str {
        match self {
            Self::AppleWave => "Cascade wave, Aura bloom, word sweep, breathing dots & depth",
            Self::Gentle => "Smooth spring scroll, soft highlight & bloom",
            Self::Minimal => "Crisp focus transition without extra effects",
        }
    }

    /// Parse a persisted preset key.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "wave" | "apple_wave" | "apple" => Some(Self::AppleWave),
            "gentle" => Some(Self::Gentle),
            "minimal" => Some(Self::Minimal),
            _ => None,
        }
    }

    /// Critically damped `(stiffness, damping)` pair for this preset.
    pub const fn spring_params(self) -> (f32, f32) {
        match self {
            Self::AppleWave => (APPLE_SPRING_STIFFNESS, APPLE_SPRING_DAMPING),
            Self::Gentle => (GENTLE_SPRING_STIFFNESS, GENTLE_SPRING_DAMPING),
            Self::Minimal => (MINIMAL_SPRING_STIFFNESS, MINIMAL_SPRING_DAMPING),
        }
    }

    /// Whether visible lines arrive with direction-ordered phase stagger.
    pub const fn uses_cascade(self) -> bool {
        matches!(self, Self::AppleWave)
    }

    /// Whether the active line paints a wide GPU Aura bloom pad.
    pub const fn uses_bloom(self) -> bool {
        matches!(self, Self::AppleWave | Self::Gentle)
    }

    /// Whether the active word uses a feathered left-to-right sweep mask.
    pub const fn uses_sweep(self) -> bool {
        matches!(self, Self::AppleWave)
    }

    /// Whether active words lift gently on vocal attack and settle back down.
    pub const fn uses_lift(self) -> bool {
        matches!(self, Self::AppleWave | Self::Gentle)
    }

    /// Whether long instrumental gaps paint animated breathing dots.
    pub const fn uses_interlude_dots(self) -> bool {
        matches!(self, Self::AppleWave)
    }

    /// Whether distant lines receive subtle horizontal optical softness.
    pub const fn uses_optical_softness(self) -> bool {
        matches!(self, Self::AppleWave)
    }
}

/// Bell-arc attack-and-settle envelope (`0.0` at rest, peaks near `1.0`,
/// softly settles to `0.35` when a syllable completes).
pub fn word_lift_envelope(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 {
        return 0.0;
    }
    let p = progress.clamp(0.0, 1.0);
    let arc = (PI * p).sin().max(0.0).powf(0.85) * 0.65;
    let settle = (1.0 - (-p * 4.0).exp()) * 0.35;
    (arc + settle).clamp(0.0, 1.0)
}

/// Smooth ease curve for feathered left-to-right word sweep progress.
pub fn eased_sweep_progress(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 {
        return 0.0;
    }
    let p = progress.clamp(0.0, 1.0);
    let smooth = p * p * (3.0 - 2.0 * p);
    p * 0.65 + smooth * 0.35
}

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

/// Computed per-dot state for rendering breathing interlude dots (`...`).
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

/// Detect intro and mid-track instrumental gaps `>= 4_500 ms`.
pub fn detect_interludes(engine: &LyricsEngine) -> Vec<InterludeGap> {
    let track = engine.track();
    if !track.synced || track.lines.is_empty() {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    let mut prev_end: Option<u64> = None;
    for (idx, line) in track.lines.iter().enumerate() {
        let Some(start_ms) = line.start_ms else {
            continue;
        };
        let gap_start = prev_end.unwrap_or(0);
        if start_ms.saturating_sub(gap_start) >= INTERLUDE_MIN_GAP_MS {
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

/// Conservative detector for full-line parenthetical backing vocals.
pub fn is_background_vocal_line(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.chars().count() <= 2 {
        return false;
    }
    let Some(inner) = trimmed
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    let mut depth = 0i32;
    for ch in inner.chars() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0 && !inner.trim().is_empty()
}

/// Ease-out transition for hover / manual-scroll clarity reveal (`150 ms` on,
/// `280 ms` off). Returns `(next_clarity, still_moving)`.
pub fn step_clarity(current: f32, reveal: bool, dt_secs: f32, snap: bool) -> (f32, bool) {
    let target = if reveal { 1.0 } else { 0.0 };
    if snap {
        return (target, false);
    }
    let duration = if reveal {
        CLARITY_REVEAL_SECS
    } else {
        CLARITY_SETTLE_SECS
    };
    let dt = dt_secs.clamp(0.0, MAX_SPRING_DT);
    let step = dt / duration;
    let diff = target - current;
    if diff.abs() <= step || diff.abs() < 0.005 {
        (target, false)
    } else {
        let eased = (1.0 - (-dt * (4.0 / duration)).exp()).max(step * 0.5);
        let next = (current + diff * eased).clamp(0.0, 1.0);
        if (target - next).abs() < 0.005 {
            (target, false)
        } else {
            (next, true)
        }
    }
}

/// Per-element playhead interpolator smoothing 21-42 ms OS audio callback
/// steps into silky 60/120 Hz word-sweep progression.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothPlayhead {
    last_raw_ms: u64,
    last_generation: u64,
    last_playing: bool,
    extrap_ms: f32,
}

impl SmoothPlayhead {
    /// Reset interpolator state (on track switch or seek).
    pub fn reset(&mut self) {
        self.last_raw_ms = 0;
        self.last_generation = 0;
        self.last_playing = false;
        self.extrap_ms = 0.0;
    }

    /// Sample a smoothly advancing playhead position in milliseconds.
    pub fn sample(
        &mut self,
        raw_ms: u64,
        generation: u64,
        playing: bool,
        dt_secs: f32,
        duration_ms: u64,
    ) -> u64 {
        let changed = raw_ms != self.last_raw_ms
            || generation != self.last_generation
            || playing != self.last_playing;
        if changed || !playing {
            self.last_raw_ms = raw_ms;
            self.last_generation = generation;
            self.last_playing = playing;
            self.extrap_ms = 0.0;
            return raw_ms;
        }
        let dt_ms = (dt_secs.max(0.0) * 1_000.0).min(50.0);
        #[expect(
            clippy::cast_precision_loss,
            reason = "MAX_PLAYHEAD_EXTRAP_MS is 60 which is exact in f32"
        )]
        let max_extrap = MAX_PLAYHEAD_EXTRAP_MS as f32;
        self.extrap_ms = (self.extrap_ms + dt_ms).min(max_extrap);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "extrap_ms is clamped to 0.0..=60.0"
        )]
        let add_ms = self.extrap_ms.round() as u64;
        let out = raw_ms.saturating_add(add_ms);
        if duration_ms > 0 {
            out.min(duration_ms)
        } else {
            out
        }
    }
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

#[cfg(test)]
#[path = "lyrics_motion_tests.rs"]
mod tests;
