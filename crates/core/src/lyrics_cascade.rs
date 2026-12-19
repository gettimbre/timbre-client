//! Direction-ordered cascading bead-wave spring bank for synced lyrics.
//!
//! Ensures forward and backward line scrolls only stretch gaps temporarily,
//! never compressing or overlapping adjacent visible lyric lines.

use crate::lyrics::{MAX_SPRING_DT, SpringScroll};
use crate::lyrics_motion::LyricsMotionPreset;

/// Per-rank phase delay in seconds for cascading bead-wave arrival.
pub const CASCADE_STAGGER_SECS: f32 = 0.028;
/// Maximum stagger rank so trailing lines lag at most `140 ms`.
pub const CASCADE_MAX_RANK: usize = 5;
/// Jumps larger than `2.2 * line_height_px` move as one cohesive sheet.
pub const SEEK_JUMP_LINE_FACTOR: f32 = 2.2;

/// Critically damped scroll spring with an optional launch delay for wave stagger.
#[derive(Clone, Copy, Debug)]
pub struct DelayedSpring {
    spring: SpringScroll,
    active_target: f32,
    pending_target: f32,
    delay_remaining: f32,
}

impl DelayedSpring {
    /// Create a settled delayed spring at `initial`.
    pub const fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            spring: SpringScroll::new_with_params(initial, stiffness, damping),
            active_target: initial,
            pending_target: initial,
            delay_remaining: 0.0,
        }
    }

    /// Update spring stiffness and damping in place without losing position.
    pub fn set_tuning(&mut self, stiffness: f32, damping: f32) {
        self.spring.set_tuning(stiffness, damping);
    }

    /// Current spring position.
    pub const fn position(self) -> f32 {
        self.spring.position()
    }

    /// Immediately snap to `target` and cancel any queued delay.
    pub fn snap(&mut self, target: f32) {
        self.spring.snap(target);
        self.active_target = target;
        self.pending_target = target;
        self.delay_remaining = 0.0;
    }

    /// Retarget toward `target` after waiting `delay_secs` (`0.0` starts immediately).
    pub fn retarget(&mut self, target: f32, delay_secs: f32) {
        if !target.is_finite() || (target - self.pending_target).abs() < 0.05 {
            return;
        }
        self.pending_target = target;
        if delay_secs <= 0.0 {
            self.active_target = target;
            self.delay_remaining = 0.0;
        } else {
            self.delay_remaining = delay_secs;
        }
    }

    /// Advance the delay timer and integrate the underlying spring.
    pub fn step(&mut self, dt_secs: f32) -> f32 {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return self.spring.position();
        }
        let mut rem = dt_secs.min(MAX_SPRING_DT);
        if self.delay_remaining > 0.0 {
            if rem < self.delay_remaining {
                self.delay_remaining -= rem;
                return self.spring.step(self.active_target, rem);
            }
            let pre = self.delay_remaining;
            self.delay_remaining = 0.0;
            self.spring.step(self.active_target, pre);
            rem -= pre;
            self.active_target = self.pending_target;
        }
        self.spring.step(self.active_target, rem)
    }

    /// Whether this spring is still waiting on a delay or moving toward target.
    pub fn is_moving(self) -> bool {
        self.delay_remaining > 0.0
            || self.spring.velocity().abs() > 0.01
            || (self.pending_target - self.spring.position()).abs() > 0.05
    }
}

/// Direction-ordered per-line cascading spring bank ensuring gaps only stretch,
/// never compress or overlap, during forward and backward scrolling.
#[derive(Clone, Debug, Default)]
pub struct CascadeWave {
    base: SpringScroll,
    lines: Vec<DelayedSpring>,
    last_target: f32,
}

impl CascadeWave {
    /// Construct an empty wave bank.
    pub fn new() -> Self {
        Self::default()
    }

    /// Base scroll position shared with manual wheel and click-to-seek state.
    pub const fn position(&self) -> f32 {
        self.base.position()
    }

    /// Current velocity of the base scroll spring.
    pub const fn velocity(&self) -> f32 {
        self.base.velocity()
    }

    /// Per-line scroll offset (falls back to the base spring position).
    pub fn offset_for(&self, line_idx: usize) -> f32 {
        self.lines
            .get(line_idx)
            .map_or_else(|| self.base.position(), |slot| slot.position())
    }

    /// Resize line slots to match the loaded lyrics track.
    pub fn ensure_lines(&mut self, line_count: usize, stiffness: f32, damping: f32) {
        self.base.set_tuning(stiffness, damping);
        if self.lines.len() != line_count {
            let pos = self.base.position();
            self.lines
                .resize_with(line_count, || DelayedSpring::new(pos, stiffness, damping));
        }
        for slot in &mut self.lines {
            slot.set_tuning(stiffness, damping);
        }
    }

    /// Snap base and all per-line springs immediately to `target`.
    pub fn snap_all(&mut self, target: f32) {
        self.base.snap(target);
        self.last_target = target;
        for slot in &mut self.lines {
            slot.snap(target);
        }
    }

    /// Step base and per-line staggered springs for one animation frame.
    ///
    /// Returns `(base_scroll_y, any_moving)`.
    #[expect(
        clippy::too_many_arguments,
        reason = "wave step needs line count, target, visible band, line height, preset, reduced motion, and dt"
    )]
    pub fn step(
        &mut self,
        line_count: usize,
        target: f32,
        visible_start: usize,
        visible_end: usize,
        line_height_px: f32,
        preset: LyricsMotionPreset,
        snap: bool,
        dt_secs: f32,
    ) -> (f32, bool) {
        let (stiffness, damping) = preset.spring_params();
        self.ensure_lines(line_count, stiffness, damping);
        if snap {
            self.snap_all(target);
            return (self.base.position(), false);
        }
        let target_changed = (target - self.last_target).abs() > 0.05;
        let jump_dist = (target - self.base.position()).abs();
        let long_jump = jump_dist > SEEK_JUMP_LINE_FACTOR * line_height_px.max(1.0);
        let cascade = preset.uses_cascade() && !long_jump;

        if target_changed {
            let forward = target >= self.base.position();
            let vis_lo = visible_start.min(line_count);
            let vis_hi = visible_end.min(line_count).max(vis_lo);
            let span = vis_hi.saturating_sub(vis_lo);
            for (idx, slot) in self.lines.iter_mut().enumerate() {
                let delay = if !cascade || span == 0 {
                    0.0
                } else {
                    let rank = stagger_rank(idx, vis_lo, vis_hi, forward);
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "rank is clamped to 0..=5 which is exact in f32"
                    )]
                    let rank_f = rank as f32;
                    rank_f * CASCADE_STAGGER_SECS
                };
                slot.retarget(target, delay);
            }
            self.last_target = target;
        }

        let base_pos = self.base.step(target, dt_secs);
        let mut moving = self.base.velocity().abs() > 0.01 || (target - base_pos).abs() > 0.05;
        for slot in &mut self.lines {
            let _ = slot.step(dt_secs);
            if slot.is_moving() {
                moving = true;
            }
        }
        enforce_non_colliding(
            &mut self.lines,
            visible_start,
            visible_end,
            target >= base_pos,
        );
        (base_pos, moving)
    }
}

fn stagger_rank(idx: usize, vis_lo: usize, vis_hi: usize, forward: bool) -> usize {
    if idx < vis_lo {
        if forward { 0 } else { CASCADE_MAX_RANK }
    } else if idx >= vis_hi {
        if forward { CASCADE_MAX_RANK } else { 0 }
    } else if forward {
        (idx - vis_lo).min(CASCADE_MAX_RANK)
    } else {
        (vis_hi - 1 - idx).min(CASCADE_MAX_RANK)
    }
}

/// Ensure adjacent lines in the visible band never compress past their leader.
fn enforce_non_colliding(
    lines: &mut [DelayedSpring],
    visible_start: usize,
    visible_end: usize,
    forward: bool,
) {
    let hi = visible_end.min(lines.len());
    let lo = visible_start.min(hi);
    if hi - lo < 2 {
        return;
    }
    if forward {
        for idx in (lo + 1)..hi {
            let leader = lines.get(idx - 1).map_or(0.0, |s| s.position());
            if let Some(slot) = lines.get_mut(idx)
                && slot.position() > leader
            {
                slot.spring.snap_pos_keep_vel(leader);
            }
        }
    } else {
        for idx in (lo..(hi - 1)).rev() {
            let leader = lines.get(idx + 1).map_or(0.0, |s| s.position());
            if let Some(slot) = lines.get_mut(idx)
                && slot.position() < leader
            {
                slot.spring.snap_pos_keep_vel(leader);
            }
        }
    }
}
