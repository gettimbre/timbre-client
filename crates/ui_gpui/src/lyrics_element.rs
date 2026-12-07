//! Zero-rebuild 60/120fps word-synced lyrics element (`SpringLyricsElement`).
//!
//! Reads `Arc<PlaybackClock>` directly inside `paint` via
//! `window.request_animation_frame()`, caches pre-shaped `ShapedLine` words
//! across frames in element state, drives scroll via `SpringScroll`, and
//! handles click-to-seek directly on the hitbox.

use crate::lyrics_paint::{
    ShapedLyricLine, lyrics_content_height, paint_visible_lines, resolve_clicked_timestamp,
    shape_lyrics_once, target_scroll_for_line,
};
use crate::scrubber_element::SeekCallback;
use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, EntityId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Length, MouseButton, MouseDownEvent,
    Pixels, ScrollWheelEvent, Style, Window, px,
};
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use timbre_client_core::{LyricsEngine, SpringScroll};
use timbre_client_kernel::{PlaybackClock, PlaybackState, ThemeMode};

const MANUAL_SCROLL_RESUME_MS: u64 = 4_000;

struct ManualScrollState {
    offset_bits: AtomicU32,
    active: AtomicBool,
    last_scroll_ms: AtomicU64,
    max_scroll_bits: AtomicU32,
}

impl ManualScrollState {
    fn new() -> Self {
        Self {
            offset_bits: AtomicU32::new(0),
            active: AtomicBool::new(false),
            last_scroll_ms: AtomicU64::new(0),
            max_scroll_bits: AtomicU32::new(0),
        }
    }

    fn reset(&self) {
        self.offset_bits.store(0, Ordering::Release);
        self.active.store(false, Ordering::Release);
        self.last_scroll_ms.store(0, Ordering::Release);
    }

    fn load_f32(slot: &AtomicU32) -> f32 {
        let val = f32::from_bits(slot.load(Ordering::Acquire));
        if val.is_finite() { val } else { 0.0 }
    }

    fn store_f32(slot: &AtomicU32, val: f32) {
        let safe = if val.is_finite() { val } else { 0.0 };
        slot.store(safe.to_bits(), Ordering::Release);
    }
}

struct LyricsPaintState {
    track_id: Option<u64>,
    engine: Option<Arc<LyricsEngine>>,
    font_size_bits: u32,
    last_width: f32,
    lines: Vec<ShapedLyricLine>,
    spring: SpringScroll,
    last_frame: Option<Instant>,
    manual: Arc<ManualScrollState>,
}

impl LyricsPaintState {
    fn empty() -> Self {
        Self {
            track_id: None,
            engine: None,
            font_size_bits: 0,
            last_width: 0.0,
            lines: Vec::new(),
            spring: SpringScroll::new(0.0),
            last_frame: None,
            manual: Arc::new(ManualScrollState::new()),
        }
    }
}

/// Custom GPUI element rendering spring-scrolled, word-illuminated lyrics.
pub struct SpringLyricsElement {
    id: ElementId,
    track_key: u64,
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    font_size_px: f32,
    line_height_px: f32,
    on_seek: Option<SeekCallback>,
}

impl SpringLyricsElement {
    /// Construct a new living lyrics element bound to `engine` and `clock`.
    pub fn new(
        id: impl Into<ElementId>,
        track_key: u64,
        engine: Arc<LyricsEngine>,
        clock: Arc<PlaybackClock>,
        theme: ThemeMode,
    ) -> Self {
        Self {
            id: id.into(),
            track_key,
            engine,
            clock,
            theme,
            font_size_px: 26.0,
            line_height_px: 48.0,
            on_seek: None,
        }
    }

    /// Override lyric font size and vertical line spacing.
    #[must_use]
    pub fn typography(mut self, font_size_px: f32, line_height_px: f32) -> Self {
        self.font_size_px = font_size_px.max(12.0);
        self.line_height_px = line_height_px.max(self.font_size_px * 1.2);
        self
    }

    /// Attach a host seek callback triggered when the user clicks a lyric line.
    #[must_use]
    pub fn on_seek(mut self, callback: SeekCallback) -> Self {
        self.on_seek = Some(callback);
        self
    }
}

impl IntoElement for SpringLyricsElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SpringLyricsElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        let mut style = Style::default();
        style.size.width = Length::Definite(gpui::relative(1.0));
        style.size.height = Length::Definite(gpui::relative(1.0));
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(global_id) = id else {
            return;
        };
        let (hit_targets, manual_scroll) = window
            .with_element_state::<LyricsPaintState, (Vec<(u64, f32, f32)>, Arc<ManualScrollState>)>(
                global_id,
                |prev, window| {
                    let mut state = prev.unwrap_or_else(LyricsPaintState::empty);
                    let targets = self.paint_frame(&mut state, bounds, window);
                    let manual_ref = Arc::clone(&state.manual);
                    ((targets, manual_ref), state)
                },
            );

        // Capture the owning leaf view during paint because `Window::current_view()`
        // is only valid during layout/paint, never inside mouse dispatch callbacks.
        let view_id = window.current_view();
        register_lyrics_listeners(
            window,
            view_id,
            hitbox.clone(),
            hit_targets,
            manual_scroll,
            Arc::clone(&self.clock),
            self.on_seek.clone(),
            self.line_height_px,
        );
    }
}

impl SpringLyricsElement {
    fn paint_frame(
        &self,
        state: &mut LyricsPaintState,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) -> Vec<(u64, f32, f32)> {
        let viewport_height = f32::from(bounds.size.height);
        let viewport_width = f32::from(bounds.size.width);
        let font_bits = self.font_size_px.to_bits();
        let engine_changed = !state
            .engine
            .as_ref()
            .is_some_and(|prev_eng| Arc::ptr_eq(prev_eng, &self.engine));
        let track_changed = state.track_id != Some(self.track_key)
            || engine_changed
            || state.font_size_bits != font_bits;
        let width_changed = (viewport_width - state.last_width).abs() > 1.0;
        if track_changed || width_changed {
            state.lines = shape_lyrics_once(
                &self.engine,
                self.font_size_px,
                self.line_height_px,
                viewport_width,
                window,
            );
            state.last_width = viewport_width;
        }
        if track_changed {
            state.track_id = Some(self.track_key);
            state.engine = Some(Arc::clone(&self.engine));
            state.font_size_bits = font_bits;
            state.last_frame = None;
            state.manual.reset();
        }

        let max_scroll = (lyrics_content_height(&state.lines) - viewport_height).max(0.0);
        ManualScrollState::store_f32(&state.manual.max_scroll_bits, max_scroll);

        let snap = self.clock.snapshot();
        let synced = self.engine.track().synced;
        let active_line = synced
            .then(|| self.engine.active_line(snap.position_ms))
            .flatten();
        let manual_active = is_manual_scroll_active(&state.manual, synced);
        let target_scroll = if manual_active {
            ManualScrollState::load_f32(&state.manual.offset_bits).clamp(0.0, max_scroll)
        } else {
            target_scroll_for_line(
                &state.lines,
                active_line.unwrap_or(0),
                self.line_height_px,
                viewport_height,
            )
        };
        let now = Instant::now();
        let scroll_y = match state.last_frame {
            None => {
                state.spring.snap(target_scroll);
                state.spring.position()
            }
            Some(prev_at) => state.spring.step(
                target_scroll,
                now.saturating_duration_since(prev_at).as_secs_f32(),
            ),
        };
        if !manual_active {
            ManualScrollState::store_f32(
                &state.manual.offset_bits,
                scroll_y.clamp(0.0, max_scroll),
            );
        }
        state.last_frame = Some(now);

        let mut targets = Vec::new();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_visible_lines(
                &state.lines,
                &self.engine,
                snap.position_ms,
                snap.duration_ms,
                active_line,
                bounds,
                scroll_y,
                self.theme,
                &mut targets,
                window,
            );
        });

        let spring_moving = state.spring.velocity().abs() > 0.01
            || (target_scroll - state.spring.position()).abs() > 0.05;
        if (synced && snap.state == PlaybackState::Playing) || spring_moving {
            window.request_animation_frame();
        }
        targets
    }
}

fn is_manual_scroll_active(manual: &ManualScrollState, synced: bool) -> bool {
    if !synced {
        return true;
    }
    if !manual.active.load(Ordering::Acquire) {
        return false;
    }
    let since = unix_now_ms().saturating_sub(manual.last_scroll_ms.load(Ordering::Acquire));
    if since < MANUAL_SCROLL_RESUME_MS {
        return true;
    }
    manual.active.store(false, Ordering::Release);
    false
}

#[expect(
    clippy::too_many_arguments,
    reason = "lyrics pointer listeners need view id, hitbox, click targets, scroll state, clock, callback, and line height"
)]
fn register_lyrics_listeners(
    window: &mut Window,
    view_id: EntityId,
    hitbox: Hitbox,
    hit_targets: Vec<(u64, f32, f32)>,
    manual_scroll: Arc<ManualScrollState>,
    seek_clock: Arc<PlaybackClock>,
    seek_cb: Option<SeekCallback>,
    line_height_px: f32,
) {
    let wheel_hitbox = hitbox.clone();
    let wheel_scroll = Arc::clone(&manual_scroll);
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !wheel_hitbox.is_hovered(window) {
            return;
        }
        let delta_y = f32::from(event.delta.pixel_delta(px(line_height_px)).y);
        if !delta_y.is_finite() || delta_y.abs() < 0.01 {
            return;
        }
        let max_scroll = ManualScrollState::load_f32(&wheel_scroll.max_scroll_bits).max(0.0);
        let cur = ManualScrollState::load_f32(&wheel_scroll.offset_bits);
        let next = (cur - delta_y).clamp(0.0, max_scroll);
        ManualScrollState::store_f32(&wheel_scroll.offset_bits, next);
        wheel_scroll.active.store(true, Ordering::Release);
        wheel_scroll
            .last_scroll_ms
            .store(unix_now_ms(), Ordering::Release);
        cx.stop_propagation();
        cx.notify(view_id);
    });

    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }
        if let Some(start_ms) = resolve_clicked_timestamp(&hit_targets, f32::from(event.position.y))
        {
            manual_scroll.active.store(false, Ordering::Release);
            if let Some(cb) = &seek_cb {
                cb(start_ms, cx);
            } else {
                seek_clock.seek_ms(start_ms);
            }
            cx.notify(view_id);
        }
    });
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
