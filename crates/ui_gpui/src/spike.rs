//! Interactive Round 5 GPUI rendering spike window.
//!
//! Isolates continuously animating elements inside dedicated leaf views
//! (`AmbientView`, `SphereView`, `LyricsView`, `ScrubberView`) while caching
//! static chrome subtrees via `AnyView::cached(...)`.

use crate::chrome_views::{SphereSelectorView, TopBarControlsView, TransportButtonsView};
use crate::failures::WINDOW_OPEN_FAILED;
use crate::log_events::{SPIKE_WINDOW_OPENED, THEME_CHANGED};
use crate::spike_data::{
    PALETTE_PRESETS, SAMPLE_DURATION_MS, SAMPLE_RATE_HZ, StderrLogger, sample_enhanced_lyrics,
    spawn_simulated_dac_clock,
};
use crate::theme::tokens_for;
use crate::views::{
    AmbientView, LyricsView, ScrubberView, SphereView, cached_fill, cached_fixed, cached_flex_full,
    cached_flex_h,
};
use gpui::{
    AnyView, App, Application, Bounds, Context, Entity, FocusHandle, KeyDownEvent, Render, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{
    ClientFailure, Level, Logger, PlaybackClock, PlaybackState, RecoveryKind, SmokedPalette,
    SphereMode, ThemeMode, Value,
};

struct SpikeView {
    focus: FocusHandle,
    theme: ThemeMode,
    palette_idx: usize,
    sphere_mode: SphereMode,
    playing: bool,
    clock: Arc<PlaybackClock>,
    stop_ticker: Arc<AtomicBool>,
    logger: Arc<dyn Logger>,
    ambient: Entity<AmbientView>,
    brand_sphere: Entity<SphereView>,
    hero_sphere: Entity<SphereView>,
    lyrics: Entity<LyricsView>,
    scrubber: Entity<ScrubberView>,
    top_controls: Entity<TopBarControlsView>,
    sphere_selector: Entity<SphereSelectorView>,
    transport_buttons: Entity<TransportButtonsView>,
}

impl Drop for SpikeView {
    fn drop(&mut self) {
        self.stop_ticker.store(true, Ordering::Release);
    }
}

impl SpikeView {
    fn new(logger: Arc<dyn Logger>, cx: &mut Context<Self>) -> Self {
        let clock = Arc::new(PlaybackClock::new());
        clock.set_track(SAMPLE_DURATION_MS, SAMPLE_RATE_HZ);
        clock.set_state(PlaybackState::Playing);
        let stop_ticker = Arc::new(AtomicBool::new(false));
        spawn_simulated_dac_clock(Arc::clone(&clock), Arc::clone(&stop_ticker));

        let theme = ThemeMode::Mono;
        let sphere_mode = SphereMode::Playing;
        let playing = true;
        let lyrics_engine = Arc::new(LyricsEngine::new(sample_enhanced_lyrics()));

        let ambient = cx.new(|_| AmbientView::new(theme, None, playing));
        let brand_sphere =
            cx.new(|_| SphereView::new("brand-sphere", sphere_mode, 24.0, theme, playing));
        let hero_sphere =
            cx.new(|_| SphereView::new("hero-sphere", sphere_mode, 64.0, theme, playing));
        let lyrics = cx.new(|_| LyricsView::new(1, lyrics_engine, Arc::clone(&clock), theme));
        let scrubber = cx.new(|_| ScrubberView::new(Arc::clone(&clock), theme));

        let weak_theme = cx.weak_entity();
        let weak_pal = cx.weak_entity();
        let top_controls = cx.new(|_| TopBarControlsView {
            theme,
            palette_idx: 0,
            on_theme: Arc::new(move |next_theme, cx| {
                let _ = weak_theme.update(cx, |this, cx| this.set_theme(next_theme, cx));
            }),
            on_palette: Arc::new(move |idx, cx| {
                let _ = weak_pal.update(cx, |this, cx| this.set_palette(idx, cx));
            }),
        });

        let weak_sphere = cx.weak_entity();
        let sphere_selector = cx.new(|_| SphereSelectorView {
            theme,
            selected: sphere_mode,
            on_select: Arc::new(move |mode, cx| {
                let _ = weak_sphere.update(cx, |this, cx| this.set_sphere_mode(mode, cx));
            }),
        });

        let weak_play = cx.weak_entity();
        let weak_restart = cx.weak_entity();
        let transport_buttons = cx.new(|_| TransportButtonsView {
            theme,
            playing,
            on_toggle_play: Arc::new(move |cx| {
                let _ = weak_play.update(cx, Self::toggle_play);
            }),
            on_restart: Arc::new(move |cx| {
                let _ = weak_restart.update(cx, Self::restart);
            }),
        });

        Self {
            focus: cx.focus_handle(),
            theme,
            palette_idx: 0,
            sphere_mode,
            playing,
            clock,
            stop_ticker,
            logger,
            ambient,
            brand_sphere,
            hero_sphere,
            lyrics,
            scrubber,
            top_controls,
            sphere_selector,
            transport_buttons,
        }
    }

    fn active_palette(&self) -> Option<SmokedPalette> {
        (self.theme == ThemeMode::Song).then(|| {
            PALETTE_PRESETS
                .get(self.palette_idx)
                .map_or(SmokedPalette::MONO_DARK, |preset| preset.palette)
        })
    }

    fn sync_leaf_views(&self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let palette = self.active_palette();
        let mode = self.sphere_mode;
        let playing = self.playing;
        self.ambient
            .update(cx, |v, cx| v.set_state(theme, palette, playing, cx));
        self.brand_sphere
            .update(cx, |v, cx| v.set_state(mode, theme, playing, cx));
        self.hero_sphere
            .update(cx, |v, cx| v.set_state(mode, theme, playing, cx));
        self.lyrics.update(cx, |v, cx| v.set_theme(theme, cx));
        self.scrubber.update(cx, |v, cx| v.set_theme(theme, cx));
        self.top_controls.update(cx, |v, cx| {
            v.theme = theme;
            v.palette_idx = self.palette_idx;
            cx.notify();
        });
        self.sphere_selector.update(cx, |v, cx| {
            v.theme = theme;
            v.selected = mode;
            cx.notify();
        });
        self.transport_buttons.update(cx, |v, cx| {
            v.theme = theme;
            v.playing = playing;
            cx.notify();
        });
    }

    fn set_theme(&mut self, next: ThemeMode, cx: &mut Context<Self>) {
        if self.theme == next {
            return;
        }
        self.theme = next;
        self.logger.emit(
            Level::Info,
            THEME_CHANGED,
            &[("theme", Value::Str(next.label()))],
        );
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn set_palette(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.palette_idx = idx;
        let palette = self.active_palette();
        let theme = self.theme;
        let playing = self.playing;
        self.ambient
            .update(cx, |v, cx| v.set_state(theme, palette, playing, cx));
        self.top_controls.update(cx, |v, cx| {
            v.palette_idx = idx;
            cx.notify();
        });
    }

    fn set_sphere_mode(&mut self, mode: SphereMode, cx: &mut Context<Self>) {
        self.sphere_mode = mode;
        let theme = self.theme;
        let playing = self.playing;
        self.brand_sphere
            .update(cx, |v, cx| v.set_state(mode, theme, playing, cx));
        self.hero_sphere
            .update(cx, |v, cx| v.set_state(mode, theme, playing, cx));
        self.sphere_selector.update(cx, |v, cx| {
            v.selected = mode;
            cx.notify();
        });
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        self.playing = !self.playing;
        self.clock.set_state(if self.playing {
            PlaybackState::Playing
        } else {
            PlaybackState::Paused
        });
        if self.sphere_mode == SphereMode::Playing && !self.playing {
            self.sphere_mode = SphereMode::Exploring;
        } else if self.sphere_mode == SphereMode::Exploring && self.playing {
            self.sphere_mode = SphereMode::Playing;
        }
        self.sync_leaf_views(cx);
        cx.notify();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.clock.seek_ms(0);
        // Notify both timeline leaves so restarting while paused repaints immediately.
        self.lyrics.update(cx, |_, cx| cx.notify());
        self.scrubber.update(cx, |_, cx| cx.notify());
    }

    fn render_sidebar(&self) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        div()
            .w(px(260.0))
            .h_full()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .bg(tokens.pane_sidebar)
            .border_r_1()
            .border_color(tokens.line)
            .child(
                div()
                    .p(px(16.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_card)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .child(AnyView::from(self.hero_sphere.clone()).cached(cached_fixed(64.0, 64.0)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .child(self.sphere_mode.label()),
                    ),
            )
            .child(AnyView::from(self.sphere_selector.clone()).cached(cached_flex_full()))
    }

    fn render_transport_bar(&self) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        div()
            .h(px(64.0))
            .px(px(20.0))
            .flex()
            .items_center()
            .gap(px(16.0))
            .bg(tokens.pane_transport)
            .border_t_1()
            .border_color(tokens.line)
            .child(AnyView::from(self.transport_buttons.clone()).cached(cached_fixed(160.0, 32.0)))
            .child(AnyView::from(self.scrubber.clone()).cached(cached_flex_h(16.0)))
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child("Space: Play/Pause | Click or drag timeline | Click lyric to seek"),
            )
    }
}

impl Render for SpikeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        div()
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "space" {
                    this.toggle_play(cx);
                }
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(AnyView::from(self.ambient.clone()).cached(cached_fill())),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(48.0))
                            .px(px(16.0))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .bg(tokens.pane_sidebar)
                            .border_b_1()
                            .border_color(tokens.line)
                            .child(
                                AnyView::from(self.brand_sphere.clone())
                                    .cached(cached_fixed(24.0, 24.0)),
                            )
                            .child(
                                AnyView::from(self.top_controls.clone())
                                    .cached(cached_flex_h(48.0)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .child(self.render_sidebar())
                            .child(
                                div().flex_1().h_full().px(px(48.0)).py(px(24.0)).child(
                                    AnyView::from(self.lyrics.clone()).cached(cached_fill()),
                                ),
                            ),
                    )
                    .child(self.render_transport_bar()),
            )
    }
}

/// Launch the interactive Round 5 GPUI desktop rendering spike.
pub fn run_spike() {
    let logger: Arc<dyn Logger> = Arc::new(StderrLogger);
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1120.0), px(740.0)), cx);
        let view_logger = Arc::clone(&logger);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            |_window, cx| cx.new(|cx| SpikeView::new(view_logger, cx)),
        );
        match opened {
            Ok(_) => {
                logger.emit(
                    Level::Info,
                    SPIKE_WINDOW_OPENED,
                    &[("width", Value::Int(1120)), ("height", Value::Int(740))],
                );
                cx.activate(true);
            }
            Err(err) => {
                let failure = ClientFailure::new(
                    WINDOW_OPEN_FAILED,
                    RecoveryKind::Internal,
                    "Failed to open desktop window.",
                )
                .with_detail(err.to_string());
                logger.emit(
                    Level::Error,
                    SPIKE_WINDOW_OPENED,
                    &[
                        ("code", Value::Str(failure.code.as_str())),
                        (
                            "detail",
                            Value::Str(failure.detail.as_deref().unwrap_or("")),
                        ),
                    ],
                );
            }
        }
    });
}
