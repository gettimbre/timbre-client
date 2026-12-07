//! Minimalist GPUI-native motion primitives: an analytical critically damped
//! spring (`Spring`) shared by the sidebar active pill and drawer tab underline,
//! `ease_out_cubic` for the paint-time Expand lyrics intro, and rail layout
//! constants.

use std::time::{Duration, Instant};

/// Height of one primary sidebar navigation row in logical pixels.
pub const SIDEBAR_ROW_HEIGHT_PX: f32 = 34.0;
/// Vertical gap between primary sidebar navigation rows in logical pixels.
pub const SIDEBAR_ROW_GAP_PX: f32 = 2.0;
/// Resting height of the `3x16` active sidebar accent pill.
pub const SIDEBAR_INDICATOR_HEIGHT_PX: f32 = 16.0;
/// Vertical centering offset of the resting pill within its row.
pub const SIDEBAR_INDICATOR_TOP_OFFSET_PX: f32 =
    (SIDEBAR_ROW_HEIGHT_PX - SIDEBAR_INDICATOR_HEIGHT_PX) * 0.5;
/// Resting width of the active underline below a `text_tab`.
pub const TEXT_TAB_UNDERLINE_WIDTH_PX: f32 = 16.0;

/// Angular frequency (`rad/s`) for critically damped (`zeta = 1`) accent rails.
/// Produces 2% residual at ~194 ms with zero overshoot from rest.
pub const SPRING_OMEGA: f32 = 30.0;
/// Positional settle tolerance in logical pixels.
pub const SPRING_EPS_POS: f32 = 0.25;
/// Velocity settle tolerance in logical pixels per second (`>= omega * eps_pos`
/// so rest-start arrivals settle on the `0.25 px` position boundary while rapid
/// retarget overshoots still settle cleanly on velocity).
pub const SPRING_EPS_VEL: f32 = 8.0;
/// Paint-time Expand lyrics glyph fade-in duration.
pub const LYRICS_INTRO: Duration = Duration::from_millis(180);
/// Delay before showing a quiet `"Loading..."` hint on slow async detail loads.
pub const LOADING_HINT_DELAY: Duration = Duration::from_millis(400);

/// Analytical critically damped (`zeta = 1`) 1D spring supporting continuous
/// position and velocity carryover across rapid mid-flight retargets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    x0: f32,
    v0: f32,
    target: f32,
    t0: Instant,
}

impl Spring {
    /// Construct a settled spring resting at `x` at `now`.
    pub const fn new_at(x: f32, now: Instant) -> Self {
        Self {
            x0: x,
            v0: 0.0,
            target: x,
            t0: now,
        }
    }

    /// Current spring target in logical pixels.
    pub const fn target(self) -> f32 {
        self.target
    }

    /// Sample exact `(position, velocity)` at `now`, snapping cleanly to
    /// `(target, 0.0)` once both position and velocity tolerances are satisfied.
    pub fn sample(self, now: Instant) -> (f32, f32) {
        let dt = now.saturating_duration_since(self.t0).as_secs_f32();
        self.sample_dt(dt)
    }

    /// Sample exact `(position, velocity)` at elapsed seconds `dt >= 0`.
    pub fn sample_dt(self, dt: f32) -> (f32, f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return (self.x0, self.v0);
        }
        let c1 = self.x0 - self.target;
        let c2 = self.v0 + SPRING_OMEGA * c1;
        let decay = (-SPRING_OMEGA * dt).exp();
        let x = self.target + (c1 + c2 * dt) * decay;
        let v = (c2 - SPRING_OMEGA * (c1 + c2 * dt)) * decay;
        if !x.is_finite() || !v.is_finite() {
            return (self.target, 0.0);
        }
        if (x - self.target).abs() <= SPRING_EPS_POS && v.abs() <= SPRING_EPS_VEL {
            (self.target, 0.0)
        } else {
            (x, v)
        }
    }

    /// Returns `true` once the spring has converged within tolerances at `now`.
    pub fn settled(self, now: Instant) -> bool {
        let (x, v) = self.sample(now);
        (x - self.target).abs() <= SPRING_EPS_POS && v.abs() <= SPRING_EPS_VEL
    }

    /// Retarget the spring to `next_target` at `now`, preserving live position
    /// and velocity so rapid clicks glide without jumping or stalling.
    /// Retargeting to the current target is a no-op.
    pub fn retarget(&mut self, next_target: f32, now: Instant) -> bool {
        if !next_target.is_finite() || (self.target - next_target).abs() <= 1e-4 {
            return false;
        }
        let (x, v) = self.sample(now);
        self.x0 = x;
        self.v0 = v;
        self.target = next_target;
        self.t0 = now;
        true
    }

    /// Snap immediately to `target` with zero velocity (used when appearing from
    /// hidden or when reduced motion is enabled).
    pub fn snap(&mut self, target: f32, now: Instant) {
        let safe = if target.is_finite() { target } else { 0.0 };
        self.x0 = safe;
        self.v0 = 0.0;
        self.target = safe;
        self.t0 = now;
    }
}

/// Smooth ease-out-cubic curve `1 - (1 - t)^3` (initial slope 3, no cusp).
pub fn ease_out_cubic(t: f32) -> f32 {
    if !t.is_finite() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let inv = 1.0 - t;
    (1.0 - inv * inv * inv).clamp(0.0, 1.0)
}

/// Top offset (in logical px relative to the nav list container) of the resting
/// `3x16` accent bar for a `0..6` sidebar row index.
pub fn sidebar_indicator_top_px(row_idx: usize) -> f32 {
    let idx_f = f32::from(u16::try_from(row_idx).unwrap_or(0));
    idx_f * (SIDEBAR_ROW_HEIGHT_PX + SIDEBAR_ROW_GAP_PX) + SIDEBAR_INDICATOR_TOP_OFFSET_PX
}

/// Vertical center (in logical px) of the resting `3x16` accent bar for `row_idx`.
pub fn sidebar_indicator_center_px(row_idx: usize) -> f32 {
    sidebar_indicator_top_px(row_idx) + SIDEBAR_INDICATOR_HEIGHT_PX * 0.5
}
