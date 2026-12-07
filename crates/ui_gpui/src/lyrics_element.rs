//! Zero-rebuild 60/120fps word-synced lyrics element (`SpringLyricsElement`).
//!
//! Reads `Arc<PlaybackClock>` directly inside `paint` via
//! `window.request_animation_frame()`, caches pre-shaped `ShapedLine` words
//! across frames in element state, drives scroll via `SpringScroll`, and
//! handles click-to-seek directly on the hitbox.

use crate::lyrics_paint::{
    ShapedLyricLine, paint_visible_lines, resolve_clicked_timestamp, shape_lyrics_once,
    target_scroll_offset,
};
use crate::scrubber_element::SeekCallback;
use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Length, MouseButton, MouseDownEvent,
    Pixels, Style, Window,
};
use std::panic::Location;
use std::sync::Arc;
use std::time::Instant;
use timbre_client_core::{LyricsEngine, SpringScroll};
use timbre_client_kernel::{PlaybackClock, PlaybackState, ThemeMode};

struct LyricsPaintState {
    track_id: Option<u64>,
    engine: Option<Arc<LyricsEngine>>,
    font_size_bits: u32,
    last_width_bits: u32,
    lines: Vec<ShapedLyricLine>,
    spring: SpringScroll,
    last_frame: Option<Instant>,
}

impl LyricsPaintState {
    fn empty() -> Self {
        Self {
            track_id: None,
            engine: None,
            font_size_bits: 0,
            last_width_bits: 0,
            lines: Vec::new(),
            spring: SpringScroll::new(0.0),
            last_frame: None,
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
        let track_key = self.track_key;
        let engine = Arc::clone(&self.engine);
        let clock = Arc::clone(&self.clock);
        let theme = self.theme;
        let font_size_px = self.font_size_px;
        let line_height_px = self.line_height_px;
        let hitbox_clone = hitbox.clone();
        let viewport_height = f32::from(bounds.size.height);
        let viewport_width_bits = f32::from(bounds.size.width).to_bits();

        let hit_targets = window.with_element_state::<LyricsPaintState, Vec<(u64, f32, f32)>>(
            global_id,
            |prev, window| {
                let mut state = prev.unwrap_or_else(LyricsPaintState::empty);
                let font_bits = font_size_px.to_bits();
                let engine_changed = !state
                    .engine
                    .as_ref()
                    .is_some_and(|prev_eng| Arc::ptr_eq(prev_eng, &engine));
                let track_changed = state.track_id != Some(track_key)
                    || engine_changed
                    || state.font_size_bits != font_bits;
                if track_changed {
                    state.lines = shape_lyrics_once(&engine, font_size_px, window);
                    state.track_id = Some(track_key);
                    state.engine = Some(Arc::clone(&engine));
                    state.font_size_bits = font_bits;
                    state.last_frame = None;
                }
                state.last_width_bits = viewport_width_bits;

                let snap = clock.snapshot();
                let active_line = engine.active_line(snap.position_ms);
                let target_scroll =
                    target_scroll_offset(active_line.unwrap_or(0), line_height_px, viewport_height);
                let now = Instant::now();
                let scroll_y = match state.last_frame {
                    None => {
                        state.spring.snap(target_scroll);
                        state.spring.position()
                    }
                    Some(prev_at) => {
                        let dt = now.saturating_duration_since(prev_at).as_secs_f32();
                        state.spring.step(target_scroll, dt)
                    }
                };
                state.last_frame = Some(now);

                let mut targets = Vec::new();
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint_visible_lines(
                        &state.lines,
                        &engine,
                        snap.position_ms,
                        snap.duration_ms,
                        active_line,
                        bounds,
                        scroll_y,
                        line_height_px,
                        theme,
                        &mut targets,
                        window,
                    );
                });

                let spring_moving = state.spring.velocity().abs() > 0.01
                    || (target_scroll - state.spring.position()).abs() > 0.05;
                if snap.state == PlaybackState::Playing || spring_moving {
                    window.request_animation_frame();
                }

                (targets, state)
            },
        );

        let seek_clock = Arc::clone(&self.clock);
        let seek_cb = self.on_seek.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox_clone.is_hovered(window)
            {
                return;
            }
            if let Some(start_ms) =
                resolve_clicked_timestamp(&hit_targets, f32::from(event.position.y))
            {
                if let Some(cb) = &seek_cb {
                    cb(start_ms, cx);
                } else {
                    seek_clock.seek_ms(start_ms);
                }
                window.request_animation_frame();
            }
        });
    }
}
