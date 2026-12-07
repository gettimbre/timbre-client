//! Motion tokens and pure frame math. Transitions are sampled from an
//! `Instant` kept in `MotionState`, so a remounted surface never replays and a
//! settled window requests zero frames.

use std::time::Duration;

/// Height of one primary sidebar navigation row in logical pixels.
pub const SIDEBAR_ROW_HEIGHT_PX: f32 = 34.0;
/// Vertical gap between primary sidebar navigation rows in logical pixels.
pub const SIDEBAR_ROW_GAP_PX: f32 = 2.0;
/// Resting height of the `3x16` active sidebar accent indicator.
pub const SIDEBAR_INDICATOR_HEIGHT_PX: f32 = 16.0;
/// Vertical centering offset of the resting indicator within its row.
pub const SIDEBAR_INDICATOR_TOP_OFFSET_PX: f32 =
    (SIDEBAR_ROW_HEIGHT_PX - SIDEBAR_INDICATOR_HEIGHT_PX) * 0.5;
/// Initial height of the sidebar indicator when fading in from hidden.
pub const SIDEBAR_INDICATOR_SEED_HEIGHT_PX: f32 = 4.0;
/// Resting width of the active underline below a `text_tab`.
pub const TEXT_TAB_UNDERLINE_WIDTH_PX: f32 = 16.0;
/// Initial width of the active underline when switching drawer tabs.
pub const TEXT_TAB_UNDERLINE_SEED_WIDTH_PX: f32 = 6.0;

/// Unit cubic Bezier curve `((0, 0), (x1, y1), (x2, y2), (1, 1))`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

/// Fast-out-slow-in curve for restrained content entrances.
pub const ENTER: CubicBezier = CubicBezier::new(0.0, 0.0, 0.0, 1.0);
/// Soft-start, long-settle curve for point-to-point indicator glide.
pub const GLIDE: CubicBezier = CubicBezier::new(0.33, 0.0, 0.1, 1.0);

impl CubicBezier {
    /// Construct a cubic Bezier easing curve from its two inner control points.
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// Sample `y(t)` at normalized time `x`, clamping outputs into `[0.0, 1.0]`.
    pub fn sample(self, x: f32) -> f32 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        axis(self.solve(x), self.y1, self.y2).clamp(0.0, 1.0)
    }

    fn solve(self, x: f32) -> f32 {
        let mut u = x;
        for _ in 0..8 {
            let err = axis(u, self.x1, self.x2) - x;
            if err.abs() < 1e-5 {
                return u;
            }
            let slope = axis_slope(u, self.x1, self.x2);
            if slope.abs() < 1e-6 {
                break;
            }
            u = (u - err / slope).clamp(0.0, 1.0);
        }
        // Newton stalls where dx/du approaches zero (such as ENTER near u = 0).
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        for _ in 0..32 {
            u = f32::midpoint(lo, hi);
            if axis(u, self.x1, self.x2) < x {
                lo = u;
            } else {
                hi = u;
            }
        }
        u
    }
}

fn coeffs(p1: f32, p2: f32) -> (f32, f32, f32) {
    let c = 3.0 * p1;
    let b = 3.0 * (p2 - p1) - c;
    (1.0 - c - b, b, c)
}

fn axis(u: f32, p1: f32, p2: f32) -> f32 {
    let (a, b, c) = coeffs(p1, p2);
    ((a * u + b) * u + c) * u
}

fn axis_slope(u: f32, p1: f32, p2: f32) -> f32 {
    let (a, b, c) = coeffs(p1, p2);
    (3.0 * a * u + 2.0 * b) * u + c
}

/// Normalized linear progress in `[0.0, 1.0]` for `elapsed / total`.
pub fn progress(elapsed: Duration, total: Duration) -> f32 {
    if total.is_zero() || elapsed >= total {
        return 1.0;
    }
    (elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
}

/// Remap normalized time `t` onto `[start, end]`, clamped to `[0.0, 1.0]`.
pub fn window(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if t >= end { 1.0 } else { 0.0 };
    }
    ((t - start) / (end - start)).clamp(0.0, 1.0)
}

/// Linear interpolation between `a` and `b`.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Sampled entrance transform for one animation frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnterFrame {
    /// Element opacity in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Horizontal offset in logical pixels relative to resting bounds.
    pub dx: f32,
    /// Vertical offset in logical pixels relative to resting bounds.
    pub dy: f32,
}

/// Static motion timing and travel parameters for an entrance transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnterSpec {
    /// Total duration of the transition.
    pub duration: Duration,
    /// Initial horizontal offset in logical pixels at `t = 0`.
    pub dx: f32,
    /// Initial vertical offset in logical pixels at `t = 0`.
    pub dy: f32,
    /// Normalized time `[0.0, 1.0]` at which opacity finishes reaching `1.0`.
    pub fade_end: f32,
    /// Normalized delay `[0.0, 1.0]` before motion and fade begin.
    pub delay: f32,
}

impl EnterSpec {
    const fn new(ms: u64, dx: f32, dy: f32, fade_end: f32) -> Self {
        Self {
            duration: Duration::from_millis(ms),
            dx,
            dy,
            fade_end,
            delay: 0.0,
        }
    }

    const fn delayed(self, delay: f32) -> Self {
        Self { delay, ..self }
    }

    /// Flip horizontal and vertical travel directions for reverse transitions.
    #[must_use]
    pub const fn mirrored(self) -> Self {
        Self {
            dx: -self.dx,
            dy: -self.dy,
            ..self
        }
    }

    /// Sample this entrance at `elapsed`, returning `None` once settled.
    /// `floor` is the opacity an interrupted transition had reached; travel
    /// scales down with `(1 - floor)` so rapid clicks never flash or jerk.
    pub fn frame(self, elapsed: Duration, floor: f32) -> Option<EnterFrame> {
        if elapsed >= self.duration {
            return None;
        }
        let floor = if floor.is_finite() {
            floor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = progress(elapsed, self.duration);
        let reach = (1.0 - ENTER.sample(window(t, self.delay, 1.0))) * (1.0 - floor);
        let fade = ENTER.sample(window(t, self.delay, self.fade_end));
        Some(EnterFrame {
            opacity: lerp(floor, 1.0, fade),
            dx: self.dx * reach,
            dy: self.dy * reach,
        })
    }
}

/// Peer sidebar navigation tab transition (downward; mirrored for upward).
pub const PEER: EnterSpec = EnterSpec::new(180, 0.0, 8.0, 0.6);
/// Push into Album Detail (or switching detail to detail).
pub const PUSH: EnterSpec = EnterSpec::new(240, 24.0, 0.0, 0.55);
/// Pop from Album Detail back to the Albums gallery.
pub const POP: EnterSpec = EnterSpec::new(200, -16.0, 0.0, 0.55);
/// Detail body reveal when async Artist/Playlist/Album data resolves.
pub const DETAIL: EnterSpec = EnterSpec::new(160, 0.0, 6.0, 0.6);
/// Right Queue/Lyrics drawer open content slide.
pub const DRAWER_OPEN: EnterSpec = EnterSpec::new(220, 20.0, 0.0, 0.6);
/// Right drawer Queue <-> Lyrics tab body slide (toward Lyrics; mirrored for Queue).
pub const DRAWER_TAB: EnterSpec = EnterSpec::new(170, 12.0, 0.0, 0.6);
/// Full-bleed Expand cover and metadata entrance.
pub const EXPAND_COVER: EnterSpec = EnterSpec::new(280, 0.0, 16.0, 0.55);
/// Staggered Expand lyrics column entrance.
pub const EXPAND_LYRICS: EnterSpec = EXPAND_COVER.delayed(0.15);
/// Expand top bar chrome fade-in.
pub const EXPAND_CHROME: EnterSpec = EnterSpec::new(140, 0.0, 0.0, 1.0);
/// Floating Settings popover rise and fade.
pub const SETTINGS: EnterSpec = EnterSpec::new(150, 0.0, 8.0, 0.65);
/// Floating recovery toast rise and fade.
pub const TOAST: EnterSpec = EnterSpec::new(160, 0.0, 10.0, 0.65);
/// Topbar Album Detail back chevron entrance driven by a Push transition.
pub const BACK_CHEVRON: EnterSpec = EnterSpec::new(140, -4.0, 0.0, 1.0);
/// Duration of the active underline expansion on drawer tab switches.
pub const UNDERLINE: Duration = Duration::from_millis(160);
/// Duration of the sidebar indicator appear animation when returning from hidden.
pub const INDICATOR_APPEAR: Duration = Duration::from_millis(150);

// Pin the invariant that Push keeps frames alive for the entire Back chevron entrance.
const _: () = assert!(BACK_CHEVRON.duration.as_millis() <= PUSH.duration.as_millis());

/// Sampled geometry and opacity of the `3x16` sidebar active indicator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorFrame {
    /// Vertical center of the bar relative to the nav container in logical px.
    pub center: f32,
    /// Height of the bar in logical pixels (`4..=16`).
    pub height: f32,
    /// Opacity of the bar in `[0.0, 1.0]`.
    pub opacity: f32,
}

impl IndicatorFrame {
    /// Top offset in logical pixels derived from `center` and `height`.
    pub fn top(self) -> f32 {
        self.center - self.height * 0.5
    }

    /// Resting `16px` full-opacity indicator at `center`.
    pub const fn rest(center: f32) -> Self {
        Self {
            center,
            height: SIDEBAR_INDICATOR_HEIGHT_PX,
            opacity: 1.0,
        }
    }

    /// Seeded `4px` zero-opacity indicator at `center` for appear animations.
    pub const fn seed(center: f32) -> Self {
        Self {
            center,
            height: SIDEBAR_INDICATOR_SEED_HEIGHT_PX,
            opacity: 0.0,
        }
    }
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

/// Glide duration scaling mildly with row distance (`180ms` for 0..=1, capped at `260ms`).
pub fn indicator_duration(row_delta: usize) -> Duration {
    let rows = u64::try_from(row_delta.min(5)).unwrap_or(5);
    Duration::from_millis((160 + 20 * rows).max(180))
}

/// Sample the sidebar indicator traveling from `from` to `to_center`, returning
/// `None` once `elapsed >= total`.
pub fn indicator_frame(
    from: IndicatorFrame,
    to_center: f32,
    elapsed: Duration,
    total: Duration,
) -> Option<IndicatorFrame> {
    if elapsed >= total {
        return None;
    }
    let t = progress(elapsed, total);
    Some(IndicatorFrame {
        center: lerp(from.center, to_center, GLIDE.sample(t)),
        height: lerp(from.height, SIDEBAR_INDICATOR_HEIGHT_PX, ENTER.sample(t)),
        opacity: lerp(from.opacity, 1.0, ENTER.sample(window(t, 0.0, 0.6))),
    })
}

/// Sample the expanding active tab underline width (`6px -> 16px`).
pub fn underline_width(elapsed: Duration) -> f32 {
    if elapsed >= UNDERLINE {
        return TEXT_TAB_UNDERLINE_WIDTH_PX;
    }
    let t = progress(elapsed, UNDERLINE);
    lerp(
        TEXT_TAB_UNDERLINE_SEED_WIDTH_PX,
        TEXT_TAB_UNDERLINE_WIDTH_PX,
        ENTER.sample(t),
    )
}
