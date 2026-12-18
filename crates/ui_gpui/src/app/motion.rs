//! GPUI-native motion primitives: analytical critically damped [`Spring`]
//! shared by accent rails, stage transitions, album hero flight, and the
//! Expand sheet, plus [`MotionSlot`] and zero-X-ray veil helpers.

use crate::scale::px;
use gpui::{AnyElement, Background, canvas, div, prelude::*};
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
/// Positional settle tolerance in logical pixels for pixel-space rails.
pub const SPRING_EPS_POS: f32 = 0.25;
/// Velocity settle tolerance in logical pixels per second (`>= omega * eps_pos`
/// so rest-start arrivals settle on the `0.25 px` position boundary while rapid
/// retarget overshoots still settle cleanly on velocity).
pub const SPRING_EPS_VEL: f32 = 8.0;

/// Unit-progress (`0..=1`) spring tolerances for transitions and sheet flights.
pub const UNIT_EPS_POS: f32 = 0.002;
/// Unit-progress velocity settle tolerance (`s^-1`).
pub const UNIT_EPS_VEL: f32 = 0.06;

/// Angular frequency for top-level tab switches (~194 ms to 2% residual).
pub const STAGE_TAB_OMEGA: f32 = 30.0;
/// Angular frequency for Album Detail open and hero cover flight (~243 ms).
pub const STAGE_ALBUM_OPEN_OMEGA: f32 = 24.0;
/// Angular frequency for Album Detail back slide (~208 ms).
pub const STAGE_ALBUM_BACK_OMEGA: f32 = 28.0;
/// Angular frequency for Search body phase/filter transitions (~194 ms).
pub const SEARCH_BODY_OMEGA: f32 = 30.0;
/// Angular frequency for Expand fullscreen sheet enter (~265 ms).
pub const EXPAND_ENTER_OMEGA: f32 = 22.0;
/// Angular frequency for Expand fullscreen sheet exit (~208 ms, shorter exit).
pub const EXPAND_EXIT_OMEGA: f32 = 28.0;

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
    omega: f32,
    eps_pos: f32,
    eps_vel: f32,
}

impl Spring {
    /// Construct a settled rail spring resting at `x` at `now`.
    pub const fn new_at(x: f32, now: Instant) -> Self {
        Self::new_with_params(x, now, SPRING_OMEGA, SPRING_EPS_POS, SPRING_EPS_VEL)
    }

    /// Construct a settled spring with custom stiffness and settle tolerances.
    pub const fn new_with_params(
        x: f32,
        now: Instant,
        omega: f32,
        eps_pos: f32,
        eps_vel: f32,
    ) -> Self {
        Self {
            x0: x,
            v0: 0.0,
            target: x,
            t0: now,
            omega,
            eps_pos,
            eps_vel,
        }
    }

    /// Current spring target.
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
        let w = self.omega;
        let c1 = self.x0 - self.target;
        let c2 = self.v0 + w * c1;
        let decay = (-w * dt).exp();
        let x = self.target + (c1 + c2 * dt) * decay;
        let v = (c2 - w * (c1 + c2 * dt)) * decay;
        if !x.is_finite() || !v.is_finite() {
            return (self.target, 0.0);
        }
        if (x - self.target).abs() <= self.eps_pos && v.abs() <= self.eps_vel {
            (self.target, 0.0)
        } else {
            (x, v)
        }
    }

    /// Returns `true` once the spring has converged within tolerances at `now`.
    pub fn settled(self, now: Instant) -> bool {
        let (x, v) = self.sample(now);
        (x - self.target).abs() <= self.eps_pos && v.abs() <= self.eps_vel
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

    /// Retarget with a new angular frequency `omega`, preserving live position
    /// and velocity (used for asymmetric enter/exit sheet speeds).
    pub fn retarget_with_omega(&mut self, next_target: f32, omega: f32, now: Instant) -> bool {
        if !next_target.is_finite() || !omega.is_finite() || omega <= 0.0 {
            return false;
        }
        if (self.target - next_target).abs() <= 1e-4 && (self.omega - omega).abs() <= 1e-4 {
            return false;
        }
        let (x, v) = self.sample(now);
        self.x0 = x;
        self.v0 = v;
        self.target = next_target;
        self.omega = omega;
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

/// Latching unit-progress transition slot driving a vertical offset and a
/// single surface veil quad (no per-child opacity, so zero X-ray shadow bleed).
#[derive(Clone, Copy, Debug)]
pub struct MotionSlot {
    spring: Spring,
    started: bool,
    start_offset_px: f32,
    veil_alpha: f32,
    active: bool,
}

impl Default for MotionSlot {
    fn default() -> Self {
        Self::idle()
    }
}

impl MotionSlot {
    /// Construct an inactive settled motion slot.
    pub fn idle() -> Self {
        Self {
            spring: Spring::new_with_params(
                1.0,
                Instant::now(),
                STAGE_TAB_OMEGA,
                UNIT_EPS_POS,
                UNIT_EPS_VEL,
            ),
            started: true,
            start_offset_px: 0.0,
            veil_alpha: 0.0,
            active: false,
        }
    }

    /// Arm a fresh transition; latches `t0` on the first sampled render so
    /// click-to-frame latency never clips the opening frames.
    pub fn trigger(&mut self, offset_px: f32, veil_alpha: f32, omega: f32, reduce_motion: bool) {
        if reduce_motion || (offset_px.abs() < 0.5 && veil_alpha <= 0.005) {
            self.clear();
            return;
        }
        let now = Instant::now();
        self.spring = Spring::new_with_params(0.0, now, omega, UNIT_EPS_POS, UNIT_EPS_VEL);
        self.started = false;
        self.start_offset_px = offset_px;
        self.veil_alpha = veil_alpha.clamp(0.0, 0.85);
        self.active = true;
    }

    /// Immediately cancel and settle the transition.
    pub fn clear(&mut self) {
        self.active = false;
        self.started = true;
    }

    /// Returns `true` while a transition is armed or still in flight.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Sample `(dy_px, veil_alpha)` at `now`, returning `None` once settled.
    pub fn sample(&mut self, now: Instant) -> Option<(f32, f32)> {
        if !self.active {
            return None;
        }
        if !self.started {
            self.spring.snap(0.0, now);
            let _ = self.spring.retarget(1.0, now);
            self.started = true;
            return Some((self.start_offset_px, self.veil_alpha));
        }
        let (p, _) = self.spring.sample(now);
        if self.spring.settled(now) {
            self.active = false;
            return None;
        }
        let rem = (1.0 - p).clamp(0.0, 1.0);
        Some((self.start_offset_px * rem, self.veil_alpha * rem))
    }
}

/// Wrap a full-height stage element in a spring-driven vertical slide and
/// single-quad surface veil (no per-child opacity, zero X-ray bleed).
pub(crate) fn motion_wrap_fill(
    child: AnyElement,
    sample: Option<(f32, f32)>,
    veil_bg: Background,
    veil_radius_px: f32,
) -> AnyElement {
    let Some((dy, alpha)) = sample else {
        return child;
    };
    let mut layer = div()
        .relative()
        .size_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_hidden()
        .child(
            div()
                .relative()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .top(px(dy))
                .child(child),
        );
    if alpha > 0.005 {
        layer = layer.child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(veil_radius_px))
                .bg(veil_bg),
        );
    }
    layer
        .child(
            canvas(
                |_, _, _| {},
                |_, (), window, _| {
                    window.request_animation_frame();
                },
            )
            .absolute()
            .size_0(),
        )
        .into_any_element()
}

/// Wrap a flow-height content block (such as the Search body inside a scroll
/// view) in a spring-driven vertical slide and single-quad surface veil.
pub(crate) fn motion_wrap_flow(
    child: AnyElement,
    sample: Option<(f32, f32)>,
    veil_bg: Background,
    veil_radius_px: f32,
) -> AnyElement {
    let Some((dy, alpha)) = sample else {
        return child;
    };
    let mut layer = div().relative().w_full().min_w(px(0.0)).child(
        div()
            .relative()
            .w_full()
            .min_w(px(0.0))
            .top(px(dy))
            .child(child),
    );
    if alpha > 0.005 {
        layer = layer.child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(veil_radius_px))
                .bg(veil_bg),
        );
    }
    layer
        .child(
            canvas(
                |_, _, _| {},
                |_, (), window, _| {
                    window.request_animation_frame();
                },
            )
            .absolute()
            .size_0(),
        )
        .into_any_element()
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
