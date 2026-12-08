//! Isolated `AmbientView` and `SphereView` animating leaves.

use crate::ambient_element::AmbientGradientElement;
use crate::sphere_element::MatrixSphereElement;
use gpui::{Context, Render, SharedString, Window, prelude::*};
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{SmokedPalette, SphereMode, ThemeMode};

/// Dedicated leaf view hosting `AmbientGradientElement`.
pub struct AmbientView {
    id: SharedString,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    animate: bool,
    snap_palette: bool,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
}

impl AmbientView {
    /// Create an ambient background leaf view with the default root id.
    pub fn new(theme: ThemeMode, song_palette: Option<SmokedPalette>, animate: bool) -> Self {
        Self::with_id("ambient-bg", theme, song_palette, animate)
    }

    /// Create an ambient background leaf view with an explicit element id.
    pub fn with_id(
        id: impl Into<SharedString>,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        animate: bool,
    ) -> Self {
        Self {
            id: id.into(),
            theme,
            song_palette,
            animate,
            snap_palette: false,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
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
    /// Configure whether Aura palette changes snap immediately (reduced motion).
    pub fn set_snap_palette(&mut self, snap_palette: bool, cx: &mut Context<Self>) {
        if self.snap_palette == snap_palette {
            return;
        }
        self.snap_palette = snap_palette;
        cx.notify();
    }
}

impl Render for AmbientView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        AmbientGradientElement::new(self.id.clone(), self.theme, self.song_palette)
            .animate(self.animate)
            .snap_palette(self.snap_palette)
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
    #[cfg(all(test, feature = "spike"))]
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
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update mode, theme, or animation state and notify only this leaf view.
    #[cfg(feature = "spike")]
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
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        MatrixSphereElement::new(self.id.clone(), self.mode, self.size_px, self.theme)
            .palette(self.song_palette)
            .animate(self.animate)
    }
}
