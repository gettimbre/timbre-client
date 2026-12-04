//! Isolated animating leaf views so `window.request_animation_frame()` never
//! forces static sibling chrome subtrees to rebuild or re-layout.

use crate::ambient_element::AmbientGradientElement;
use crate::lyrics_element::SpringLyricsElement;
use crate::scrubber_element::ScrubberElement;
use crate::sphere_element::MatrixSphereElement;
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
        self.mode = mode;
        self.theme = theme;
        self.animate = animate;
        cx.notify();
    }
}

impl Render for SphereView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        MatrixSphereElement::new(self.id.clone(), self.mode, self.size_px, self.theme)
            .animate(self.animate)
    }
}

/// Dedicated leaf view hosting `SpringLyricsElement`.
pub struct LyricsView {
    track_key: u64,
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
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
            track_key,
            engine,
            clock,
            theme,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update theme and notify only this leaf view.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for LyricsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        SpringLyricsElement::new(
            "living-lyrics",
            self.track_key,
            Arc::clone(&self.engine),
            Arc::clone(&self.clock),
            self.theme,
        )
    }
}

/// Dedicated leaf view hosting `ScrubberElement`.
pub struct ScrubberView {
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    renders: Arc<AtomicU64>,
}

impl ScrubberView {
    /// Create a timeline scrubber leaf view.
    pub fn new(clock: Arc<PlaybackClock>, theme: ThemeMode) -> Self {
        Self {
            clock,
            theme,
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update theme and notify only this leaf view.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for ScrubberView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        ScrubberElement::new("scrubber", Arc::clone(&self.clock), self.theme)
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
