//! Isolated `LyricsView` animating leaf, synced timing calibration control,
//! and shared empty-lyrics engine builder.

use crate::app::motion::LYRICS_INTRO;
use crate::lyrics_element::SpringLyricsElement;
use crate::scale::px;
use crate::scrubber_element::SeekCallback;
use crate::views::lyrics_offset_bar::render_offset_bar;
use gpui::{App, Context, Hsla, Render, SharedString, Window, div, prelude::*};
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use timbre_client_core::{LyricsEngine, LyricsMotionPreset, clamp_lyrics_offset_ms};
use timbre_client_kernel::{LyricsTrack, PlaybackClock, ThemeMode};

/// Callback fired when the user adjusts or resets the synced lyrics timing offset.
pub type LyricsOffsetCallback = Arc<dyn Fn(i32, &mut App) + Send + Sync>;

/// Construct an empty [`LyricsEngine`] for tracks with no lyrics or while loading.
pub fn empty_lyrics_engine() -> Arc<LyricsEngine> {
    Arc::new(LyricsEngine::new(LyricsTrack {
        language: None,
        description: None,
        synced: false,
        lines: Vec::new(),
    }))
}

/// Pick the lyrics to show: the first synced track with lines, else the
/// first plain one; empty tracks never win.
pub fn pick_lyrics_track(tracks: &[LyricsTrack]) -> Option<LyricsTrack> {
    tracks
        .iter()
        .find(|t| t.synced && t.lines.iter().any(|l| l.start_ms.is_some()))
        .or_else(|| tracks.iter().find(|t| !t.lines.is_empty()))
        .cloned()
}

/// Dedicated leaf view hosting `SpringLyricsElement` and, for synced lyrics,
/// an unobtrusive `+/-0.25s` timing calibration bar.
pub struct LyricsView {
    id: SharedString,
    track_key: u64,
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    accent: Option<Hsla>,
    font_size_px: f32,
    line_height_px: f32,
    zoom: f32,
    offset_ms: i32,
    intro_started: Option<Instant>,
    motion_preset: LyricsMotionPreset,
    reduce_motion: bool,
    hidden: bool,
    playing: bool,
    on_seek: Option<SeekCallback>,
    on_offset_change: Option<LyricsOffsetCallback>,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
    #[cfg(test)]
    probe: std::rc::Rc<crate::lyrics_input::LyricsProbe>,
}

impl LyricsView {
    /// Create a living lyrics leaf view with default spike typography.
    #[cfg(feature = "spike")]
    pub fn new(
        track_key: u64,
        engine: Arc<LyricsEngine>,
        clock: Arc<PlaybackClock>,
        theme: ThemeMode,
    ) -> Self {
        Self::with_options(
            "living-lyrics",
            track_key,
            engine,
            clock,
            theme,
            28.0,
            48.0,
            None,
        )
    }

    /// Create a living lyrics leaf view with custom id, typography, and seek callback.
    #[expect(
        clippy::too_many_arguments,
        reason = "lyrics leaf configuration bundles id, timing engine, typography, and seek hook"
    )]
    pub fn with_options(
        id: impl Into<SharedString>,
        track_key: u64,
        engine: Arc<LyricsEngine>,
        clock: Arc<PlaybackClock>,
        theme: ThemeMode,
        font_size_px: f32,
        line_height_px: f32,
        on_seek: Option<SeekCallback>,
    ) -> Self {
        Self {
            id: id.into(),
            track_key,
            engine,
            clock,
            theme,
            accent: None,
            font_size_px,
            line_height_px,
            zoom: 1.0,
            offset_ms: 0,
            intro_started: None,
            motion_preset: LyricsMotionPreset::default(),
            reduce_motion: false,
            hidden: false,
            playing: false,
            on_seek,
            on_offset_change: None,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
            #[cfg(test)]
            probe: std::rc::Rc::default(),
        }
    }

    /// Attach a callback invoked when the user adjusts or resets the lyrics sync offset.
    pub fn set_on_offset_change(&mut self, callback: Option<LyricsOffsetCallback>) {
        self.on_offset_change = callback;
    }

    /// Current synced lyrics timing offset in milliseconds.
    pub const fn offset_ms(&self) -> i32 {
        self.offset_ms
    }

    /// Update the synced lyrics timing offset and notify only this leaf view.
    pub fn set_offset_ms(&mut self, offset_ms: i32, cx: &mut Context<Self>) {
        let clamped = clamp_lyrics_offset_ms(offset_ms);
        if self.offset_ms == clamped {
            return;
        }
        self.offset_ms = clamped;
        cx.notify();
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn probe(&self) -> std::rc::Rc<crate::lyrics_input::LyricsProbe> {
        std::rc::Rc::clone(&self.probe)
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Enlarge the typography for a large stage.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if (self.zoom - zoom).abs() > 0.01 {
            self.zoom = zoom;
            cx.notify();
        }
    }

    /// Replace the active lyrics engine on track change and notify only this leaf view.
    pub fn set_lyrics(
        &mut self,
        track_key: u64,
        engine: Arc<LyricsEngine>,
        cx: &mut Context<Self>,
    ) {
        self.track_key = track_key;
        self.engine = engine;
        cx.notify();
    }

    /// Update theme and notify only this leaf view.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        cx.notify();
    }

    /// Update the optional Aura accent used for subtle active-word halo tinting.
    pub fn set_accent(&mut self, accent: Option<Hsla>, cx: &mut Context<Self>) {
        if self.accent == accent {
            return;
        }
        self.accent = accent;
        cx.notify();
    }

    /// Update the synced lyrics choreography preset and notify only this leaf view.
    pub fn set_motion_preset(&mut self, preset: LyricsMotionPreset, cx: &mut Context<Self>) {
        if self.motion_preset == preset {
            return;
        }
        self.motion_preset = preset;
        cx.notify();
    }

    /// Update reduced-motion preference and notify only this leaf view.
    pub fn set_reduce_motion(&mut self, reduce_motion: bool, cx: &mut Context<Self>) {
        if self.reduce_motion == reduce_motion {
            return;
        }
        self.reduce_motion = reduce_motion;
        if reduce_motion {
            self.intro_started = None;
        }
        cx.notify();
    }

    /// Pause repaint scheduling while fully occluded (for example beneath Expand).
    pub fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden;
        cx.notify();
    }

    /// Track playback state so transitions into `Playing` always wake this
    /// cached leaf even when theme, accent, and lyrics did not change.
    pub fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        if playing && !self.hidden {
            cx.notify();
        }
    }

    /// Start the 180 ms Expand paint-time glyph fade-in (no-op under reduced motion).
    pub fn begin_intro(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.reduce_motion {
            self.intro_started = None;
            return;
        }
        self.intro_started = Some(now);
        cx.notify();
    }

    /// Clear any active glyph intro clock (called when Expand closes).
    pub fn clear_intro(&mut self) {
        self.intro_started = None;
    }
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        if self
            .intro_started
            .is_some_and(|t0| Instant::now().saturating_duration_since(t0) >= LYRICS_INTRO)
        {
            self.intro_started = None;
        }
        let mut el = SpringLyricsElement::new(
            self.id.clone(),
            self.track_key,
            Arc::clone(&self.engine),
            Arc::clone(&self.clock),
            self.theme,
        )
        .typography(
            self.font_size_px * self.zoom,
            self.line_height_px * self.zoom,
        )
        .accent(self.accent)
        .offset_ms(self.offset_ms)
        .intro_started(self.intro_started)
        .motion_preset(self.motion_preset)
        .reduce_motion(self.reduce_motion)
        .hidden(self.hidden);
        if let Some(cb) = &self.on_seek {
            el = el.on_seek(Arc::clone(cb));
        }
        #[cfg(test)]
        {
            el = el.probe(std::rc::Rc::clone(&self.probe));
        }
        if self.engine.track().synced && self.engine.line_count() > 0 {
            let bar = render_offset_bar(
                &self.id,
                self.theme,
                self.offset_ms,
                self.on_offset_change.as_ref(),
                cx,
            );
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h(px(0.0)).w_full().child(el))
                .child(bar)
                .into_any_element()
        } else {
            el.into_any_element()
        }
    }
}
