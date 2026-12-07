//! Pure clock-driven transition state (`MotionState`) owned by `AppViewState`.
//! All frame queries take `&self` and `now: Instant` without mutating state so
//! remounted surfaces never replay and settled views request zero frames.

use crate::app::motion::{
    BACK_CHEVRON, DETAIL, DRAWER_OPEN, DRAWER_TAB, EXPAND_CHROME, EXPAND_COVER, EXPAND_LYRICS,
    EnterFrame, EnterSpec, INDICATOR_APPEAR, IndicatorFrame, PEER, POP, PUSH, SETTINGS,
    TEXT_TAB_UNDERLINE_WIDTH_PX, TOAST, UNDERLINE, indicator_duration, indicator_frame,
    sidebar_indicator_center_px, underline_width,
};
use crate::app::state::Route;
use std::time::{Duration, Instant};

/// Directional classification of a main-stage route transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavTransitionKind {
    /// Peer sidebar tab switch (vertical `8px` drift aligned to list order).
    Peer {
        /// `true` when moving down the sidebar list or to/from Search.
        downward: bool,
    },
    /// Pushing forward into Album Detail (or switching detail to detail).
    Push,
    /// Popping back from Album Detail to the Albums gallery.
    Pop,
}

impl NavTransitionKind {
    /// Classify a transition from `prev` to `next`, returning `None` when equal.
    pub fn classify(prev: &Route, next: &Route) -> Option<Self> {
        if prev == next {
            return None;
        }
        if prev.is_album_detail() && *next == (Route::Albums { detail: None }) {
            return Some(Self::Pop);
        }
        if next.is_album_detail() {
            return Some(Self::Push);
        }
        let downward = match (
            prev.section().sidebar_index(),
            next.section().sidebar_index(),
        ) {
            (Some(a), Some(b)) => b > a,
            _ => true,
        };
        Some(Self::Peer { downward })
    }

    const fn spec(self) -> EnterSpec {
        match self {
            Self::Peer { downward: true } => PEER,
            Self::Peer { downward: false } => PEER.mirrored(),
            Self::Push => PUSH,
            Self::Pop => POP,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct StageMotion {
    kind: NavTransitionKind,
    started: Instant,
    floor: f32,
}

#[derive(Clone, Copy, Debug)]
struct IndicatorMotion {
    from: IndicatorFrame,
    to_idx: usize,
    started: Instant,
    total: Duration,
}

/// All in-flight transition clocks for the desktop shell.
#[derive(Debug, Default)]
pub struct MotionState {
    stage: Option<StageMotion>,
    detail: Option<Instant>,
    indicator: Option<IndicatorMotion>,
    drawer_open: Option<Instant>,
    drawer_tab: Option<(Instant, bool)>,
    expand: Option<Instant>,
    settings: Option<Instant>,
    toast: Option<Instant>,
}

impl MotionState {
    /// Record a route transition and update the sidebar indicator clock.
    pub fn on_route(
        &mut self,
        prev: &Route,
        next: &Route,
        before_idx: Option<usize>,
        after_idx: Option<usize>,
        now: Instant,
    ) {
        if let Some(kind) = NavTransitionKind::classify(prev, next) {
            let floor = self.stage_frame(now).map_or(0.0, |f| f.opacity);
            self.stage = Some(StageMotion {
                kind,
                started: now,
                floor,
            });
            self.detail = None;
        }
        self.retarget_indicator(before_idx, after_idx, now);
    }

    /// Retarget the `3x16` sidebar indicator from `before` to `after` without
    /// jumping when interrupting an in-flight glide.
    pub fn retarget_indicator(
        &mut self,
        before: Option<usize>,
        after: Option<usize>,
        now: Instant,
    ) {
        let Some(to_idx) = after else {
            self.indicator = None;
            return;
        };
        if before == Some(to_idx) {
            return;
        }
        let live = self.indicator.and_then(|ind| {
            let to_center = sidebar_indicator_center_px(ind.to_idx);
            let elapsed = now.saturating_duration_since(ind.started);
            indicator_frame(ind.from, to_center, elapsed, ind.total)
        });
        let (from, total) = if let Some(frame) = live {
            let row_delta = before.map_or(1, |b| b.abs_diff(to_idx));
            (frame, indicator_duration(row_delta))
        } else if let Some(prev_idx) = before {
            let from_center = sidebar_indicator_center_px(prev_idx);
            (
                IndicatorFrame::rest(from_center),
                indicator_duration(prev_idx.abs_diff(to_idx)),
            )
        } else {
            let to_center = sidebar_indicator_center_px(to_idx);
            (IndicatorFrame::seed(to_center), INDICATOR_APPEAR)
        };
        self.indicator = Some(IndicatorMotion {
            from,
            to_idx,
            started: now,
            total,
        });
    }

    /// Start the subtle detail-content entrance when async Artist, Playlist, or
    /// Album data resolves. Ignored if a main stage transition is already active.
    pub fn begin_detail(&mut self, now: Instant) {
        if self.stage_frame(now).is_some() {
            return;
        }
        self.detail = Some(now);
    }

    /// Record a right Queue/Lyrics drawer open, close, or tab switch.
    pub fn on_drawer(
        &mut self,
        was_open: bool,
        is_open: bool,
        toward_lyrics: Option<bool>,
        now: Instant,
    ) {
        if !is_open {
            self.drawer_open = None;
            self.drawer_tab = None;
            return;
        }
        if !was_open {
            self.drawer_open = Some(now);
            self.drawer_tab = None;
        } else if let Some(to_lyrics) = toward_lyrics {
            self.drawer_tab = Some((now, to_lyrics));
        }
    }

    /// Record opening or closing the full-bleed Expand overlay.
    pub fn on_expand(&mut self, open: bool, now: Instant) {
        self.expand = open.then_some(now);
    }

    /// Record opening or closing the Settings popover.
    pub fn on_settings(&mut self, open: bool, now: Instant) {
        self.settings = open.then_some(now);
    }

    /// Start the recovery toast entrance only on a `None -> Some` transition.
    pub fn on_toast_shown(&mut self, was_visible: bool, now: Instant) {
        if !was_visible {
            self.toast = Some(now);
        }
    }

    /// Clear recovery toast motion clock on dismissal.
    pub fn on_toast_cleared(&mut self) {
        self.toast = None;
    }

    /// Active main-stage route entrance frame, or `None` once settled.
    pub fn stage_frame(&self, now: Instant) -> Option<EnterFrame> {
        let m = self.stage?;
        let elapsed = now.saturating_duration_since(m.started);
        m.kind.spec().frame(elapsed, m.floor)
    }

    /// Whether the main stage is currently below full opacity (`< 1.0`).
    pub fn stage_fading(&self, now: Instant) -> bool {
        self.stage_frame(now).is_some_and(|f| f.opacity < 1.0)
    }

    /// Active detail-pane content reveal frame, or `None` once settled.
    pub fn detail_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.detail?;
        DETAIL.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Whether `StagePaneView` should request another animation frame.
    pub fn stage_busy(&self, now: Instant) -> bool {
        self.stage_frame(now).is_some() || self.detail_frame(now).is_some()
    }

    /// Active topbar Album Detail back-chevron frame during a `Push` transition.
    pub fn back_chevron_frame(&self, now: Instant) -> Option<EnterFrame> {
        let m = self.stage?;
        if m.kind != NavTransitionKind::Push {
            return None;
        }
        BACK_CHEVRON.frame(now.saturating_duration_since(m.started), 0.0)
    }

    /// Active sidebar indicator frame when traveling toward `active_idx`.
    pub fn indicator_frame_for(&self, active_idx: usize, now: Instant) -> Option<IndicatorFrame> {
        let ind = self.indicator?;
        if ind.to_idx != active_idx {
            return None;
        }
        let to_center = sidebar_indicator_center_px(ind.to_idx);
        let elapsed = now.saturating_duration_since(ind.started);
        indicator_frame(ind.from, to_center, elapsed, ind.total)
    }

    /// Active right-drawer open slide frame.
    pub fn drawer_open_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.drawer_open?;
        DRAWER_OPEN.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Active right-drawer Queue <-> Lyrics body transition frame.
    pub fn drawer_tab_frame(&self, now: Instant) -> Option<EnterFrame> {
        let (started, toward_lyrics) = self.drawer_tab?;
        let spec = if toward_lyrics {
            DRAWER_TAB
        } else {
            DRAWER_TAB.mirrored()
        };
        spec.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Active underline width (`6px -> 16px`) for the selected drawer tab.
    pub fn drawer_underline_width(&self, now: Instant) -> f32 {
        match self.drawer_tab {
            Some((started, _)) => underline_width(now.saturating_duration_since(started)),
            None => TEXT_TAB_UNDERLINE_WIDTH_PX,
        }
    }

    /// Whether the right drawer or its active tab body is below full opacity.
    pub fn drawer_fading(&self, now: Instant) -> bool {
        self.drawer_open_frame(now).is_some_and(|f| f.opacity < 1.0)
            || self.drawer_tab_frame(now).is_some_and(|f| f.opacity < 1.0)
    }

    /// Whether `DrawerPaneView` should request another animation frame.
    pub fn drawer_busy(&self, now: Instant) -> bool {
        let underline_busy = self
            .drawer_tab
            .is_some_and(|(started, _)| now.saturating_duration_since(started) < UNDERLINE);
        self.drawer_open_frame(now).is_some()
            || self.drawer_tab_frame(now).is_some()
            || underline_busy
    }

    /// Active Expand cover + metadata entrance frame.
    pub fn expand_cover_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.expand?;
        EXPAND_COVER.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Active staggered Expand lyrics column entrance frame.
    pub fn expand_lyrics_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.expand?;
        EXPAND_LYRICS.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Active Expand top-bar chrome fade-in frame.
    pub fn expand_chrome_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.expand?;
        EXPAND_CHROME.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Whether the Expand lyrics column is currently below full opacity.
    pub fn expand_lyrics_fading(&self, now: Instant) -> bool {
        self.expand_lyrics_frame(now)
            .is_some_and(|f| f.opacity < 1.0)
    }

    /// Whether `render_expand_shell` should request another animation frame.
    pub fn expand_busy(&self, now: Instant) -> bool {
        self.expand_cover_frame(now).is_some()
            || self.expand_lyrics_frame(now).is_some()
            || self.expand_chrome_frame(now).is_some()
    }

    /// Active Settings popover entrance frame.
    pub fn settings_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.settings?;
        SETTINGS.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Active recovery toast entrance frame.
    pub fn toast_frame(&self, now: Instant) -> Option<EnterFrame> {
        let started = self.toast?;
        TOAST.frame(now.saturating_duration_since(started), 0.0)
    }

    /// Whether the recovery toast is currently below full opacity.
    pub fn toast_fading(&self, now: Instant) -> bool {
        self.toast_frame(now).is_some_and(|f| f.opacity < 1.0)
    }

    /// Whether `OverlayHostView` should request another animation frame.
    pub fn overlay_busy(&self, now: Instant) -> bool {
        self.settings_frame(now).is_some() || self.toast_frame(now).is_some()
    }
}
