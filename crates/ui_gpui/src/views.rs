//! Isolated animating leaf views so `window.request_animation_frame()` never
//! forces static sibling chrome subtrees to rebuild or re-layout.

use crate::ambient_element::AmbientGradientElement;
use crate::app::state::format_duration_ms;
use crate::app::widgets::with_tnum;
use crate::lyrics_element::SpringLyricsElement;
use crate::scrubber_element::{ScrubberElement, SeekCallback};
use crate::sphere_element::MatrixSphereElement;
use crate::theme::tokens_for;
use gpui::{Context, Render, SharedString, StyleRefinement, Window, div, prelude::*, px};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{PlaybackClock, SmokedPalette, SphereMode, ThemeMode};

/// Dedicated leaf view hosting `AmbientGradientElement`.
pub struct AmbientView {
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
    renders: Arc<AtomicU64>,
}
impl AmbientView {
    /// Create an ambient background leaf view.
    pub fn new(theme: ThemeMode, song_palette: Option<SmokedPalette>, animate: bool) -> Self {
        Self {
            theme,
            song_palette,
            animate,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }
    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }
    /// Update theme, palette, or animation flag and notify only this leaf view.
    pub fn set_state(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && self.song_palette == song_palette && self.animate == animate {
            return;
        }
        self.theme = theme;
        self.song_palette = song_palette;
        self.animate = animate;
        cx.notify();
    }
}
impl Render for AmbientView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        AmbientGradientElement::new("ambient-bg", self.theme, self.song_palette)
            .animate(self.animate)
    }
}

/// Dedicated leaf view hosting a single `MatrixSphereElement`.
pub struct SphereView {
    id: SharedString,
    mode: SphereMode,
    size_px: f32,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
    renders: Arc<AtomicU64>,
}

impl SphereView {
    /// Create a sphere indicator leaf view.
    pub fn new(
        id: impl Into<SharedString>,
        mode: SphereMode,
        size_px: f32,
        theme: ThemeMode,
        animate: bool,
    ) -> Self {
        Self {
            id: id.into(),
            mode,
            size_px,
            theme,
            song_palette: None,
            animate,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update mode, theme, or animation state and notify only this leaf view.
    pub fn set_state(
        &mut self,
        mode: SphereMode,
        theme: ThemeMode,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        self.set_state_with_palette(mode, theme, self.song_palette, animate, cx);
    }

    /// Update mode, theme, song palette, or animation state for this leaf view.
    pub fn set_state_with_palette(
        &mut self,
        mode: SphereMode,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        if self.mode == mode
            && self.theme == theme
            && self.song_palette == song_palette
            && self.animate == animate
        {
            return;
        }
        self.mode = mode;
        self.theme = theme;
        self.song_palette = song_palette;
        self.animate = animate;
        cx.notify();
    }
}

impl Render for SphereView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        MatrixSphereElement::new(self.id.clone(), self.mode, self.size_px, self.theme)
            .palette(self.song_palette)
            .animate(self.animate)
    }
}

/// Dedicated leaf view hosting `SpringLyricsElement`.
pub struct LyricsView {
    id: SharedString,
    track_key: u64,
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    font_size_px: f32,
    line_height_px: f32,
    on_seek: Option<SeekCallback>,
    renders: Arc<AtomicU64>,
}

impl LyricsView {
    /// Create a living lyrics leaf view.
    pub fn new(
        track_key: u64,
        engine: Arc<LyricsEngine>,
        clock: Arc<PlaybackClock>,
        theme: ThemeMode,
    ) -> Self {
        Self {
            id: SharedString::new_static("living-lyrics"),
            track_key,
            engine,
            clock,
            theme,
            font_size_px: 26.0,
            line_height_px: 48.0,
            on_seek: None,
            renders: Arc::new(AtomicU64::new(0)),
        }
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
            font_size_px,
            line_height_px,
            on_seek,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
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
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let mut el = SpringLyricsElement::new(
            self.id.clone(),
            self.track_key,
            Arc::clone(&self.engine),
            Arc::clone(&self.clock),
            self.theme,
        )
        .typography(self.font_size_px, self.line_height_px);
        if let Some(cb) = &self.on_seek {
            el = el.on_seek(Arc::clone(cb));
        }
        el
    }
}

/// Dedicated leaf view hosting `ScrubberElement`.
pub struct ScrubberView {
    id: SharedString,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    on_seek: Option<SeekCallback>,
    renders: Arc<AtomicU64>,
}

impl ScrubberView {
    /// Create a timeline scrubber leaf view.
    pub fn new(clock: Arc<PlaybackClock>, theme: ThemeMode) -> Self {
        Self {
            id: SharedString::new_static("scrubber"),
            clock,
            theme,
            song_palette: None,
            on_seek: None,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Create a timeline scrubber leaf view wired to a host seek callback.
    pub fn with_on_seek(
        id: impl Into<SharedString>,
        clock: Arc<PlaybackClock>,
        theme: ThemeMode,
        on_seek: SeekCallback,
    ) -> Self {
        Self {
            id: id.into(),
            clock,
            theme,
            song_palette: None,
            on_seek: Some(on_seek),
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update theme and notify only this leaf view.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.set_theme_and_palette(theme, self.song_palette, cx);
    }

    /// Update theme and song palette, notifying only this leaf view when changed.
    pub fn set_theme_and_palette(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && self.song_palette == song_palette {
            return;
        }
        self.theme = theme;
        self.song_palette = song_palette;
        cx.notify();
    }
}

impl Render for ScrubberView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let mut el = ScrubberElement::new(self.id.clone(), Arc::clone(&self.clock), self.theme)
            .palette(self.song_palette);
        if let Some(cb) = &self.on_seek {
            el = el.on_seek(Arc::clone(cb));
        }
        el
    }
}

/// Tiny isolated leaf view displaying a formatted `m:ss` playback timestamp so
/// 1Hz elapsed ticks repaint only the text readout without rebuilding `TimbreApp`.
pub struct ClockLabelView {
    secs: u64,
    theme: ThemeMode,
    faint: bool,
}

impl ClockLabelView {
    /// Construct a clock label view initialized to `0:00`.
    pub fn new(theme: ThemeMode, faint: bool) -> Self {
        Self {
            secs: 0,
            theme,
            faint,
        }
    }

    /// Update displayed seconds, skipping repaint when unchanged.
    pub fn set_secs(&mut self, secs: u64, cx: &mut Context<Self>) {
        if self.secs == secs {
            return;
        }
        self.secs = secs;
        cx.notify();
    }

    /// Update theme, skipping repaint when unchanged.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        cx.notify();
    }
}

impl Render for ClockLabelView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        with_tnum(
            div()
                .w(px(40.0))
                .text_size(px(11.5))
                .text_color(if self.faint {
                    tokens.ink_faint
                } else {
                    tokens.ink_secondary
                })
                .when(self.faint, gpui::Styled::text_right),
        )
        .child(format_duration_ms(self.secs.saturating_mul(1_000)))
    }
}

pub(crate) fn cached_fill() -> StyleRefinement {
    div().size_full().style().clone()
}

pub(crate) fn cached_fixed(width: f32, height: f32) -> StyleRefinement {
    div().w(px(width)).h(px(height)).style().clone()
}

pub(crate) fn cached_flex_h(height: f32) -> StyleRefinement {
    div().flex_1().h(px(height)).style().clone()
}

pub(crate) fn cached_flex_full() -> StyleRefinement {
    div().flex_1().h_full().style().clone()
}
