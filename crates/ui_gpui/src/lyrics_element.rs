//! Zero-rebuild word-synced lyrics element (`SpringLyricsElement`).
//!
//! Reads `Arc<PlaybackClock>` inside `paint`, caches pre-shaped `ShapedLine`
//! words across frames, drives scroll via direction-ordered `CascadeWave`
//! springs (or snaps under reduced motion), compensates OS audio-sink output
//! latency, interpolates between callback steps for smooth 60/120 Hz sweep,
//! and delegates click-to-seek, wheel scrolling, and hover wake-up to `lyrics_input`.

use crate::frame_clock::schedule_repaint;
pub use crate::lyrics_input::lyrics_intro_alpha;
use crate::lyrics_input::{
    ManualScrollState, is_manual_scroll_active, manual_scroll_remaining_ms,
    register_lyrics_listeners,
};
use crate::lyrics_paint::{
    LyricsPaintState, lyrics_content_height, paint_visible_lines, shape_lyrics_once,
    target_scroll_for_line, visible_line_band,
};
use crate::scrubber_element::SeekCallback;
use gpui::{
    App, Bounds, ContentMask, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, Length, Pixels, Style, Window,
};
use std::panic::Location;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use timbre_client_core::{LyricsEngine, LyricsMotionPreset, clamp_lyrics_offset_ms};
use timbre_client_kernel::{PlaybackClock, PlaybackState, ThemeMode};

/// Custom GPUI element rendering spring-scrolled, word-illuminated lyrics.
pub struct SpringLyricsElement {
    id: ElementId,
    track_key: u64,
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    accent: Option<Hsla>,
    font_size_px: f32,
    line_height_px: f32,
    offset_ms: i32,
    intro_started: Option<Instant>,
    motion_preset: LyricsMotionPreset,
    reduce_motion: bool,
    hidden: bool,
    on_seek: Option<SeekCallback>,
    #[cfg(test)]
    probe: Option<std::rc::Rc<crate::lyrics_input::LyricsProbe>>,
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
            accent: None,
            font_size_px: 28.0,
            line_height_px: 48.0,
            offset_ms: 0,
            intro_started: None,
            motion_preset: LyricsMotionPreset::default(),
            reduce_motion: false,
            hidden: false,
            on_seek: None,
            #[cfg(test)]
            probe: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn probe(mut self, probe: std::rc::Rc<crate::lyrics_input::LyricsProbe>) -> Self {
        self.probe = Some(probe);
        self
    }

    /// Supply an optional Aura accent tint for subtle dark-mode active word glow.
    #[must_use]
    pub const fn accent(mut self, accent: Option<Hsla>) -> Self {
        self.accent = accent;
        self
    }

    /// Override lyric font size and vertical line spacing.
    #[must_use]
    pub fn typography(mut self, font_size_px: f32, line_height_px: f32) -> Self {
        self.font_size_px = font_size_px.max(12.0);
        self.line_height_px = line_height_px.max(self.font_size_px * 1.2);
        self
    }

    /// Start a paint-time 180 ms glyph alpha fade-in from `started`.
    #[must_use]
    pub fn intro_started(mut self, started: Option<Instant>) -> Self {
        self.intro_started = started;
        self
    }

    /// Select the choreography preset (`Flow`, `Spotlight`, `Kinetic`, or `Minimal`).
    #[must_use]
    pub const fn motion_preset(mut self, preset: LyricsMotionPreset) -> Self {
        self.motion_preset = preset;
        self
    }

    /// Snap scroll offsets and skip glyph intro when reduced motion is enabled.
    #[must_use]
    pub fn reduce_motion(mut self, reduce: bool) -> Self {
        self.reduce_motion = reduce;
        self
    }

    /// Pause repaint scheduling while fully occluded beneath Expand.
    #[must_use]
    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// Apply a signed user sync calibration offset in milliseconds.
    #[must_use]
    pub const fn offset_ms(mut self, offset_ms: i32) -> Self {
        self.offset_ms = clamp_lyrics_offset_ms(offset_ms);
        self
    }

    /// Attach a host seek callback triggered when the user clicks a lyric line.
    #[must_use]
    pub fn on_seek(mut self, callback: SeekCallback) -> Self {
        self.on_seek = Some(callback);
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
        cx: &mut App,
    ) {
        let Some(global_id) = id else {
            return;
        };
        let is_hovered = hitbox.is_hovered(window);
        let (hit_targets, manual_scroll) = window
            .with_element_state::<LyricsPaintState, (Vec<(u64, f32, f32)>, Arc<ManualScrollState>)>(
                global_id,
                |prev, window| {
                    let mut state = prev.unwrap_or_else(LyricsPaintState::empty);
                    state.manual.hovered.store(is_hovered, Ordering::Release);
                    state.last_hovered = is_hovered;
                    let targets = self.paint_frame(&mut state, bounds, is_hovered, window, cx);
                    let manual_ref = Arc::clone(&state.manual);
                    ((targets, manual_ref), state)
                },
            );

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
    fn sync_shaped_state(
        &self,
        state: &mut LyricsPaintState,
        viewport_width: f32,
        window: &mut Window,
    ) {
        let font_bits = f32::from(crate::scale::px(self.font_size_px)).to_bits();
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
            state.interlude_slot_h = (self.line_height_px * 0.85).clamp(28.0, 46.0);
            state.last_width = viewport_width;
        }
        if track_changed {
            state.track_id = Some(self.track_key);
            state.engine = Some(Arc::clone(&self.engine));
            state.font_size_bits = font_bits;
            state.last_offset_ms = self.offset_ms;
            state.last_frame = None;
            state.focus.clear();
            state.playhead.reset();
            state.manual.reset();
        } else if state.last_offset_ms != self.offset_ms {
            state.last_offset_ms = self.offset_ms;
            state.manual.active.store(false, Ordering::Release);
        }
    }

    fn paint_frame(
        &self,
        state: &mut LyricsPaintState,
        bounds: Bounds<Pixels>,
        is_hovered: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(u64, f32, f32)> {
        let viewport_height = crate::scale::design(bounds.size.height);
        let viewport_width = crate::scale::design(bounds.size.width);
        self.sync_shaped_state(state, viewport_width, window);
        let max_scroll = (lyrics_content_height(&state.lines) - viewport_height).max(0.0);
        ManualScrollState::store_f32(&state.manual.max_scroll_bits, max_scroll);
        let snap = self.clock.snapshot();
        let lead_ms = u64::from(self.clock.output_latency_ms());
        let raw_audible_ms = snap.position_ms.saturating_sub(lead_ms);
        let now = Instant::now();
        let est_dt = state.last_frame.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        let playing = snap.state == PlaybackState::Playing;
        let smooth_pos_ms = state.playhead.sample(
            raw_audible_ms,
            snap.generation_id,
            playing,
            est_dt,
            snap.duration_ms,
        );
        let synced = self.engine.track().synced;
        let active_line = synced
            .then(|| {
                self.engine
                    .active_line_with_offset(smooth_pos_ms, self.offset_ms)
            })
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
        let band = visible_line_band(&state.lines, state.wave.position(), viewport_height);
        let (scroll_y, _dt, motion_active) = state.step_motion(
            target_scroll,
            band,
            self.line_height_px,
            active_line,
            is_hovered || manual_active,
            self.motion_preset,
            self.reduce_motion,
            now,
        );
        if !manual_active {
            ManualScrollState::store_f32(
                &state.manual.offset_bits,
                scroll_y.clamp(0.0, max_scroll),
            );
        }
        #[cfg(test)]
        crate::lyrics_input::LyricsProbe::record(self.probe.as_deref(), bounds, scroll_y);
        let (intro_alpha, intro_active) =
            lyrics_intro_alpha(self.intro_started, self.reduce_motion, now);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_visible_lines(
                state,
                &self.engine,
                smooth_pos_ms,
                self.offset_ms,
                snap.duration_ms,
                active_line,
                bounds,
                scroll_y,
                self.font_size_px,
                intro_alpha,
                self.theme,
                self.accent,
                self.motion_preset,
                playing,
                self.reduce_motion,
                window,
            );
        });
        let moving = motion_active || intro_active;
        self.schedule_next_frame(
            state,
            target_scroll,
            moving,
            synced,
            snap.state,
            now,
            window,
            cx,
        );
        state.targets_buf.clone()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "groups animation-continuation and paused manual-scroll recenter scheduling"
    )]
    fn schedule_next_frame(
        &self,
        state: &LyricsPaintState,
        target_scroll: f32,
        motion_active: bool,
        synced: bool,
        playback_state: PlaybackState,
        now: Instant,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.hidden {
            return;
        }
        let spring_moving = !self.reduce_motion
            && (state.wave.velocity().abs() > 0.01
                || (target_scroll - state.wave.position()).abs() > 0.05);
        if spring_moving || motion_active || (synced && playback_state == PlaybackState::Playing) {
            schedule_repaint(window, cx, &state.repaint_slot, now);
        } else if let Some(rem_ms) = manual_scroll_remaining_ms(&state.manual, synced) {
            schedule_repaint(
                window,
                cx,
                &state.repaint_slot,
                now + Duration::from_millis(rem_ms.saturating_add(16)),
            );
        }
    }
}
