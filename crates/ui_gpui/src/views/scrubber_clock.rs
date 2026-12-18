//! Isolated `ScrubberView` and 1Hz `ClockLabelView` transport leaves.

use crate::app::state::format_duration_ms;
use crate::app::volume_slider::{VolumeCallback, VolumeSliderElement};
use crate::app::widgets::with_tnum;
use crate::scale::px;
use crate::scrubber_element::{ScrubberElement, SeekCallback};
use crate::theme::tokens_for_with_palette;
use gpui::{Context, Render, SharedString, Window, div, prelude::*};
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{PlaybackClock, SmokedPalette, ThemeMode};

/// Dedicated leaf view hosting `ScrubberElement`.
pub struct ScrubberView {
    id: SharedString,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    pending_position_ms: Option<u64>,
    on_seek: Option<SeekCallback>,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
}

impl ScrubberView {
    /// Create a timeline scrubber leaf view without a seek callback.
    #[cfg(feature = "spike")]
    pub fn new(clock: Arc<PlaybackClock>, theme: ThemeMode) -> Self {
        Self {
            id: SharedString::new_static("scrubber"),
            clock,
            theme,
            song_palette: None,
            pending_position_ms: None,
            on_seek: None,
            #[cfg(all(test, feature = "spike"))]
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
            pending_position_ms: None,
            on_seek: Some(on_seek),
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update theme and notify only this leaf view.
    #[cfg(feature = "spike")]
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.set_theme_and_palette(theme, self.song_palette, cx);
    }

    /// Update optimistic seek override, notifying only this leaf view on change.
    pub fn set_pending_position_ms(&mut self, position_ms: Option<u64>, cx: &mut Context<Self>) {
        if self.pending_position_ms == position_ms {
            return;
        }
        self.pending_position_ms = position_ms;
        cx.notify();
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
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        let mut el = ScrubberElement::new(self.id.clone(), Arc::clone(&self.clock), self.theme)
            .palette(self.song_palette)
            .pending_position_ms(self.pending_position_ms);
        if let Some(cb) = &self.on_seek {
            el = el.on_seek(Arc::clone(cb));
        }
        el
    }
}

/// Dedicated leaf view hosting `VolumeSliderElement` so pointer drags repaint
/// only the `96x18` slider without rebuilding `TimbreApp` or cached panes.
pub(crate) struct VolumeSliderView {
    id: SharedString,
    volume: f32,
    theme: ThemeMode,
    on_preview: VolumeCallback,
    on_commit: VolumeCallback,
}

impl VolumeSliderView {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        volume: f32,
        theme: ThemeMode,
        on_preview: VolumeCallback,
        on_commit: VolumeCallback,
    ) -> Self {
        Self {
            id: id.into(),
            volume,
            theme,
            on_preview,
            on_commit,
        }
    }

    pub(crate) fn set_state(&mut self, volume: f32, theme: ThemeMode, cx: &mut Context<Self>) {
        if (self.volume - volume).abs() < 1e-4 && self.theme == theme {
            return;
        }
        self.volume = volume;
        self.theme = theme;
        cx.notify();
    }
}

impl Render for VolumeSliderView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        VolumeSliderElement::new(
            self.id.clone(),
            self.volume,
            self.theme,
            Arc::clone(&self.on_preview),
            Arc::clone(&self.on_commit),
        )
    }
}

/// Tiny isolated leaf view displaying a formatted `m:ss` playback timestamp so
/// 1Hz elapsed ticks repaint only the text readout without rebuilding `TimbreApp`.
pub struct ClockLabelView {
    secs: u64,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    faint: bool,
}

impl ClockLabelView {
    /// Construct a clock label view initialized to `0:00`.
    pub fn new(theme: ThemeMode, faint: bool) -> Self {
        Self {
            secs: 0,
            theme,
            song_palette: None,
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

    /// Update theme and song palette, skipping repaint when unchanged.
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

impl Render for ClockLabelView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for_with_palette(self.theme, self.song_palette);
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
