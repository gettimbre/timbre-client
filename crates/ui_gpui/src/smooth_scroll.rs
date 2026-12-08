//! Frame-rate-independent smooth mouse-wheel scrolling (`SmoothScrollElement`)
//! running at native display refresh rate (`window.request_animation_frame()`)
//! with instant directional reversal, touchpad pass-through, external-reset
//! detection, and zero idle frame requests.

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, EntityId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, ScrollDelta, ScrollHandle,
    ScrollWheelEvent, UniformListScrollHandle, Window, point, px,
};
use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::time::Instant;

/// Exponential decay rate (`s^-1`) for mouse-wheel smooth scrolling.
/// Starts moving immediately on frame 0 (no sluggish spring ramp-in) and
/// settles smoothly across ~280-340 ms independent of display refresh rate.
pub const SMOOTH_SCROLL_LAMBDA: f32 = 15.0;
/// Logical pixel distance per Windows wheel line (`3 lines` -> `108 px`).
pub const PIXELS_PER_WHEEL_LINE: f32 = 36.0;
/// Settle threshold in logical pixels below which the scroll snaps and sleeps.
pub const SMOOTH_SCROLL_SETTLE_PX: f32 = 0.25;
/// Maximum step delta time to prevent jumps after window pause or wake.
const MAX_DT_SECS: f32 = 0.05;
/// Tolerance for detecting programmatic scroll resets (`scroll_to_item` / `set_offset`).
const EXTERNAL_CHANGE_EPS_PX: f32 = 1.5;

#[derive(Clone, Copy, Debug, Default)]
struct SmoothInner {
    active: bool,
    current_y: f32,
    target_y: f32,
    last_written_y: f32,
    last_frame: Option<Instant>,
}

/// Shared smooth-scroll state bound to one scrollable container.
#[derive(Clone, Debug, Default)]
pub struct SmoothScrollState {
    inner: Rc<RefCell<SmoothInner>>,
}

impl SmoothScrollState {
    /// Construct an idle smooth-scroll state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel any in-flight wheel inertia (used on touchpad input or scroll resets).
    pub fn cancel(&self) {
        let mut s = self.inner.borrow_mut();
        s.active = false;
        s.last_frame = None;
    }

    /// Returns `true` while smooth scrolling is still gliding toward its target.
    pub fn is_active(&self) -> bool {
        self.inner.borrow().active
    }

    /// Accumulate a wheel impulse (`delta_px`: positive scrolls up toward 0,
    /// negative scrolls down toward `-max_y`). Returns `true` if movement began
    /// or target changed and a repaint should be scheduled.
    pub fn apply_wheel_impulse(
        &self,
        actual_offset_y: f32,
        max_y: f32,
        delta_px: f32,
        now: Instant,
    ) -> bool {
        if !actual_offset_y.is_finite()
            || !max_y.is_finite()
            || !delta_px.is_finite()
            || max_y <= 0.5
            || delta_px.abs() < 0.01
        {
            return false;
        }
        let min_y = -max_y.max(0.0);
        let cur = actual_offset_y.clamp(min_y, 0.0);
        let mut s = self.inner.borrow_mut();
        let base_target = if s.active && (cur - s.last_written_y).abs() <= EXTERNAL_CHANGE_EPS_PX {
            if (s.target_y - s.current_y) * delta_px < 0.0 {
                s.current_y
            } else {
                s.target_y
            }
        } else {
            s.current_y = cur;
            s.last_written_y = cur;
            s.last_frame = Some(now);
            cur
        };

        let next_target = (base_target + delta_px).clamp(min_y, 0.0);
        if (next_target - s.current_y).abs() <= SMOOTH_SCROLL_SETTLE_PX {
            s.active = false;
            s.target_y = s.current_y;
            s.last_frame = None;
            return false;
        }
        s.target_y = next_target;
        s.active = true;
        if s.last_frame.is_none() {
            s.last_frame = Some(now);
        }
        true
    }

    /// Advance the smooth scroll at `now`. Returns `Some((next_y, keep_animating))`
    /// when a new offset should be written to the underlying scroll handle.
    pub fn step(&self, actual_offset_y: f32, max_y: f32, now: Instant) -> Option<(f32, bool)> {
        let mut s = self.inner.borrow_mut();
        if !s.active {
            return None;
        }
        if !actual_offset_y.is_finite()
            || (actual_offset_y - s.last_written_y).abs() > EXTERNAL_CHANGE_EPS_PX
        {
            // Respect programmatic jumps (`scroll_to_item`, `set_offset(0)`).
            s.active = false;
            s.last_frame = None;
            return None;
        }
        let min_y = -max_y.max(0.0);
        s.target_y = s.target_y.clamp(min_y, 0.0);
        s.current_y = s.current_y.clamp(min_y, 0.0);

        let dt = s.last_frame.map_or(0.0, |prev| {
            now.saturating_duration_since(prev)
                .as_secs_f32()
                .clamp(0.0, MAX_DT_SECS)
        });
        s.last_frame = Some(now);

        let next_y = step_exp_scroll(s.current_y, s.target_y, dt).clamp(min_y, 0.0);
        let settled = (s.target_y - next_y).abs() <= SMOOTH_SCROLL_SETTLE_PX;
        let final_y = if settled { s.target_y } else { next_y };
        s.current_y = final_y;
        s.last_written_y = final_y;
        if settled {
            s.active = false;
            s.last_frame = None;
        }
        Some((final_y, !settled))
    }
}

/// Pure frame-rate-independent exponential smoothing step from `current` toward `target`.
pub fn step_exp_scroll(current: f32, target: f32, dt_secs: f32) -> f32 {
    if !dt_secs.is_finite() || dt_secs <= 0.0 {
        return current;
    }
    let decay = (-SMOOTH_SCROLL_LAMBDA * dt_secs).exp();
    target + (current - target) * decay
}

/// Collection of smooth-scroll states owned by `TimbreApp`.
#[derive(Default)]
pub(crate) struct SmoothScrollStates {
    pub(crate) albums: SmoothScrollState,
    pub(crate) tracks: SmoothScrollState,
    pub(crate) artists: SmoothScrollState,
    pub(crate) artist_detail: SmoothScrollState,
    pub(crate) folders: SmoothScrollState,
    pub(crate) favorites: SmoothScrollState,
    pub(crate) playlists_list: SmoothScrollState,
    pub(crate) playlist_tracks: SmoothScrollState,
    pub(crate) album_detail: SmoothScrollState,
    pub(crate) search: SmoothScrollState,
    pub(crate) queue: SmoothScrollState,
    pub(crate) settings_devices: SmoothScrollState,
}

impl SmoothScrollStates {
    pub(crate) fn cancel_all(&self) {
        for slot in [
            &self.albums,
            &self.tracks,
            &self.artists,
            &self.artist_detail,
            &self.folders,
            &self.favorites,
            &self.playlists_list,
            &self.playlist_tracks,
            &self.album_detail,
            &self.search,
            &self.queue,
            &self.settings_devices,
        ] {
            slot.cancel();
        }
    }
}

#[derive(Clone)]
enum ScrollTarget {
    Div(ScrollHandle),
    Uniform(UniformListScrollHandle),
}

impl ScrollTarget {
    fn offset_y(&self) -> f32 {
        match self {
            Self::Div(h) => f32::from(h.offset().y),
            Self::Uniform(h) => f32::from(h.0.borrow().base_handle.offset().y),
        }
    }

    fn set_offset_y(&self, y: f32) {
        match self {
            Self::Div(h) => {
                let x = h.offset().x;
                h.set_offset(point(x, px(y)));
            }
            Self::Uniform(h) => {
                let base = h.0.borrow().base_handle.clone();
                let x = base.offset().x;
                base.set_offset(point(x, px(y)));
            }
        }
    }

    fn max_scroll_y(&self) -> f32 {
        match self {
            Self::Div(h) => f32::from(h.max_offset().height).max(0.0),
            Self::Uniform(h) => {
                let borrow = h.0.borrow();
                let from_base = f32::from(borrow.base_handle.max_offset().height).max(0.0);
                if from_base > 0.5 {
                    from_base
                } else if let Some(sz) = borrow.last_item_size {
                    f32::from(sz.contents.height - sz.item.height).max(0.0)
                } else {
                    0.0
                }
            }
        }
    }
}

/// Wrap an `.overflow_y_scroll()` element tracked by `handle` in native-refresh
/// smooth mouse-wheel scrolling.
pub(crate) fn smooth_scroll_div(
    handle: &ScrollHandle,
    state: &SmoothScrollState,
    reduce_motion: bool,
    child: impl IntoElement,
) -> AnyElement {
    SmoothScrollElement {
        target: ScrollTarget::Div(handle.clone()),
        state: state.clone(),
        reduce_motion,
        child: child.into_any_element(),
    }
    .into_any_element()
}

/// Wrap a `uniform_list` tracked by `handle` in native-refresh smooth
/// mouse-wheel scrolling.
pub(crate) fn smooth_scroll_list(
    handle: &UniformListScrollHandle,
    state: &SmoothScrollState,
    reduce_motion: bool,
    child: impl IntoElement,
) -> AnyElement {
    SmoothScrollElement {
        target: ScrollTarget::Uniform(handle.clone()),
        state: state.clone(),
        reduce_motion,
        child: child.into_any_element(),
    }
    .into_any_element()
}

struct SmoothScrollElement {
    target: ScrollTarget,
    state: SmoothScrollState,
    reduce_motion: bool,
    child: AnyElement,
}

impl IntoElement for SmoothScrollElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SmoothScrollElement {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, bool);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mut keep_animating = false;
        if !self.reduce_motion {
            let actual_y = self.target.offset_y();
            let max_y = self.target.max_scroll_y();
            if let Some((next_y, more)) = self.state.step(actual_y, max_y, Instant::now()) {
                self.target.set_offset_y(next_y);
                keep_animating = more;
            }
        } else if self.state.is_active() {
            self.state.cancel();
        }
        self.child.prepaint(window, cx);
        (hitbox, keep_animating)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (hitbox, keep_animating) = prepaint;
        if !self.reduce_motion {
            let view_id: EntityId = window.current_view();
            let wheel_hitbox = hitbox.clone();
            let target = self.target.clone();
            let state = self.state.clone();
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !wheel_hitbox.should_handle_scroll(window) {
                    return;
                }
                match event.delta {
                    ScrollDelta::Lines(lines) => {
                        if event.modifiers.shift || lines.y.abs() <= f32::EPSILON {
                            return;
                        }
                        let max_y = target.max_scroll_y();
                        if max_y <= 0.5 {
                            return;
                        }
                        let delta_px = lines.y * PIXELS_PER_WHEEL_LINE;
                        if state.apply_wheel_impulse(
                            target.offset_y(),
                            max_y,
                            delta_px,
                            Instant::now(),
                        ) {
                            cx.stop_propagation();
                            cx.notify(view_id);
                        }
                    }
                    ScrollDelta::Pixels(_) => {
                        state.cancel();
                    }
                }
            });
        }
        self.child.paint(window, cx);
        if *keep_animating {
            window.request_animation_frame();
        }
    }
}
