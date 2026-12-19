//! Lyrics motion presets, lift-and-settle and kinetic pop envelopes,
//! clarity reveal easing, and playhead smoothing.

use crate::lyrics::MAX_SPRING_DT;
use std::f32::consts::PI;

pub use crate::lyrics_cascade::{
    CASCADE_MAX_RANK, CASCADE_STAGGER_SECS, CascadeWave, DelayedSpring, SEEK_JUMP_LINE_FACTOR,
};
pub use crate::lyrics_interlude::{
    INTERLUDE_BREATH_HZ, INTERLUDE_EXIT_FADE_MS, INTERLUDE_MIN_GAP_MS, InterludeDot, InterludeGap,
    detect_interludes, interlude_dot_states, is_instrumental_marker,
};

/// Critically damped scroll spring stiffness for `Flow` (`zeta = 1.001`).
pub const FLOW_SPRING_STIFFNESS: f32 = 110.0;
/// Critically damped scroll spring damping for `Flow` (`t98 = 575 ms`).
pub const FLOW_SPRING_DAMPING: f32 = 21.0;
/// Critically damped scroll spring stiffness for `Spotlight` (`zeta = 1.000`).
pub const SPOTLIGHT_SPRING_STIFFNESS: f32 = 81.0;
/// Critically damped scroll spring damping for `Spotlight` (`t98 = 667 ms`).
pub const SPOTLIGHT_SPRING_DAMPING: f32 = 18.0;
/// Underdamped scroll spring stiffness for `Kinetic` (`zeta = 0.783`).
pub const KINETIC_SPRING_STIFFNESS: f32 = 180.0;
/// Underdamped scroll spring damping for `Kinetic` (subtle lively bounce settle).
pub const KINETIC_SPRING_DAMPING: f32 = 21.0;
/// Critically damped scroll spring stiffness for `Minimal` (`zeta = 1.000`).
pub const MINIMAL_SPRING_STIFFNESS: f32 = 225.0;
/// Critically damped scroll spring damping for `Minimal` (crisp fast settle).
pub const MINIMAL_SPRING_DAMPING: f32 = 30.0;

/// Ease-out clarity reveal duration when hovering or manually scrolling.
pub const CLARITY_REVEAL_SECS: f32 = 0.150;
/// Ease-out re-soften duration when leaving hover or resuming auto-follow.
pub const CLARITY_SETTLE_SECS: f32 = 0.280;

/// Static font-size multiplier for conservative parenthetical backing vocals.
pub const BACKGROUND_VOCAL_SCALE: f32 = 0.78;
/// Opacity multiplier for detected backing-vocal lines.
pub const BACKGROUND_VOCAL_ALPHA: f32 = 0.72;

const MAX_PLAYHEAD_EXTRAP_MS: u64 = 60;

/// User-selectable choreography profile for synced lyrics rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LyricsMotionPreset {
    /// Clean modern Apple-like wave: cascade, feathered sweep, gentle lift,
    /// subtle glyph-only luminance, and breathing interlude dots.
    #[default]
    Flow,
    /// Cinematic editorial glide: poised whole-line crossfade with deep
    /// surrounding depth attenuation and no word-by-word karaoke sweep.
    Spotlight,
    /// Expressive and bouncy: underdamped spring arrival (`zeta ~ 0.78`),
    /// punchy per-word vertical pop, and vivid accent-tinted highlight.
    Kinetic,
    /// Pure Spectral book typography: crisp fast opacity focus switch with
    /// zero cascade, zero glow, and zero word bounce.
    Minimal,
}

impl LyricsMotionPreset {
    /// All presets in UI order.
    pub const ALL: [Self; 4] = [Self::Flow, Self::Spotlight, Self::Kinetic, Self::Minimal];

    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Spotlight => "spotlight",
            Self::Kinetic => "kinetic",
            Self::Minimal => "minimal",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flow => "Flow",
            Self::Spotlight => "Spotlight",
            Self::Kinetic => "Kinetic",
            Self::Minimal => "Minimal",
        }
    }

    /// Concise summary shown beside the live preview in Settings.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Flow => "Cascading wave, feathered word sweep, gentle lift & glyph glow",
            Self::Spotlight => "Poised editorial glide, whole-line fade & cinematic depth",
            Self::Kinetic => "Bouncy spring settle, per-word pop & vivid accent highlight",
            Self::Minimal => "Crisp focus switch, pure Spectral book typography",
        }
    }

    /// Parse a persisted preset key, accepting legacy `apple_wave`/`wave`/`gentle` values.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "flow" | "wave" | "apple_wave" | "apple" => Some(Self::Flow),
            "spotlight" | "gentle" => Some(Self::Spotlight),
            "kinetic" | "bounce" | "expressive" => Some(Self::Kinetic),
            "minimal" | "clean" => Some(Self::Minimal),
            _ => None,
        }
    }

    /// Scroll spring `(stiffness, damping)` pair for this preset.
    pub const fn spring_params(self) -> (f32, f32) {
        match self {
            Self::Flow => (FLOW_SPRING_STIFFNESS, FLOW_SPRING_DAMPING),
            Self::Spotlight => (SPOTLIGHT_SPRING_STIFFNESS, SPOTLIGHT_SPRING_DAMPING),
            Self::Kinetic => (KINETIC_SPRING_STIFFNESS, KINETIC_SPRING_DAMPING),
            Self::Minimal => (MINIMAL_SPRING_STIFFNESS, MINIMAL_SPRING_DAMPING),
        }
    }

    /// Exponential settle rate (`s^-1`) driving resting-to-active line focus crossfade.
    pub const fn focus_settle_rate(self) -> f32 {
        match self {
            Self::Flow => 14.0,
            Self::Spotlight => 7.5,
            Self::Kinetic => 22.0,
            Self::Minimal => 42.0,
        }
    }

    /// Whether visible lines arrive with direction-ordered phase stagger.
    pub const fn uses_cascade(self) -> bool {
        matches!(self, Self::Flow)
    }

    /// Whether words on the active line track individual syllable/word progress.
    /// When `false`, the entire active line crossfades cohesively.
    pub const fn uses_word_progress(self) -> bool {
        matches!(self, Self::Flow | Self::Kinetic)
    }

    /// Whether the active word uses a feathered left-to-right sweep mask.
    pub const fn uses_sweep(self) -> bool {
        matches!(self, Self::Flow | Self::Kinetic)
    }

    /// Whether active words animate vertically on vocal attack.
    pub const fn uses_lift(self) -> bool {
        matches!(self, Self::Flow | Self::Kinetic)
    }

    /// Whether active words paint subtle glyph-contour luminance.
    pub const fn uses_glyph_glow(self) -> bool {
        matches!(self, Self::Flow | Self::Kinetic)
    }

    /// Whether active words emphasize a vivid accent-tinted highlight.
    pub const fn uses_vivid_accent(self) -> bool {
        matches!(self, Self::Kinetic)
    }

    /// Whether long instrumental gaps paint animated breathing dots.
    pub const fn uses_interlude_dots(self) -> bool {
        matches!(self, Self::Flow | Self::Kinetic)
    }

    /// Whether distant lines receive subtle horizontal optical softness.
    pub const fn uses_optical_softness(self) -> bool {
        matches!(self, Self::Flow | Self::Spotlight)
    }

    /// Compute the vertical offset in design pixels for an active word at `progress`.
    pub fn word_lift_px(self, font_size_px: f32, progress: f32) -> f32 {
        match self {
            Self::Flow => -(font_size_px * 0.085).clamp(1.4, 3.0) * word_lift_envelope(progress),
            Self::Kinetic => -(font_size_px * 0.185).clamp(3.0, 6.2) * word_pop_envelope(progress),
            Self::Spotlight | Self::Minimal => 0.0,
        }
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

/// Snappy front-loaded pop impulse for `Kinetic` mode (`0.0` at rest,
/// pops crisply near `0.15`, settles softly to `0.22`).
pub fn word_pop_envelope(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 {
        return 0.0;
    }
    let p = progress.clamp(0.0, 1.0);
    let rise = 1.0 - (-p * 24.0).exp();
    let decay = (-(p - 0.15).max(0.0) * 4.5).exp();
    let settle = (1.0 - (-p * 5.0).exp()) * 0.20;
    (rise * (0.82 * decay + settle)).clamp(0.0, 1.0)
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

#[cfg(test)]
#[path = "lyrics_motion_tests.rs"]
mod tests;
