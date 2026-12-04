//! Interactive Round 5 GPUI rendering spike window.

use crate::ambient_element::AmbientGradientElement;
use crate::lyrics_element::SpringLyricsElement;
use crate::scrubber_element::ScrubberElement;
use crate::sphere_element::MatrixSphereElement;
use crate::spike_data::{
    PALETTE_PRESETS, SAMPLE_DURATION_MS, SAMPLE_RATE_HZ, sample_enhanced_lyrics,
    spawn_simulated_dac_clock,
};
use crate::theme::tokens_for;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyDownEvent, Render, SharedString, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{PlaybackClock, PlaybackState, SmokedPalette, SphereMode, ThemeMode};

struct SpikeView {
    focus: FocusHandle,
    theme: ThemeMode,
    palette_idx: usize,
    sphere_mode: SphereMode,
    playing: bool,
    clock: Arc<PlaybackClock>,
    lyrics: Arc<LyricsEngine>,
    stop_ticker: Arc<AtomicBool>,
}

impl Drop for SpikeView {
    fn drop(&mut self) {
        self.stop_ticker.store(true, Ordering::Release);
    }
}

impl SpikeView {
    fn new(cx: &mut Context<Self>) -> Self {
        let clock = Arc::new(PlaybackClock::new());
        clock.set_track(SAMPLE_DURATION_MS, SAMPLE_RATE_HZ);
        clock.set_state(PlaybackState::Playing);
        let stop_ticker = Arc::new(AtomicBool::new(false));
        spawn_simulated_dac_clock(Arc::clone(&clock), Arc::clone(&stop_ticker));

        Self {
            focus: cx.focus_handle(),
            theme: ThemeMode::Mono,
            palette_idx: 0,
            sphere_mode: SphereMode::Playing,
            playing: true,
            clock,
            lyrics: Arc::new(LyricsEngine::new(sample_enhanced_lyrics())),
            stop_ticker,
        }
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
        cx.notify();
    }

    fn active_palette(&self) -> SmokedPalette {
        PALETTE_PRESETS
            .get(self.palette_idx)
            .map_or(SmokedPalette::MONO_DARK, |preset| preset.palette)
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        let mut controls = div().flex().items_center().gap(px(6.0));
        if self.theme == ThemeMode::Song {
            for (idx, preset) in PALETTE_PRESETS.iter().enumerate() {
                let selected = idx == self.palette_idx;
                controls = controls.child(
                    div()
                        .id(SharedString::from(format!("pal-{idx}")))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if selected {
                            tokens.line_hi
                        } else {
                            tokens.line
                        })
                        .bg(if selected {
                            tokens.active_fill
                        } else {
                            tokens.pane_card
                        })
                        .text_xs()
                        .text_color(if selected {
                            tokens.ink_primary
                        } else {
                            tokens.ink_secondary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.palette_idx = idx;
                            cx.notify();
                        }))
                        .child(preset.name),
                );
            }
        }

        for mode in ThemeMode::ALL {
            let selected = self.theme == mode;
            controls = controls.child(
                div()
                    .id(SharedString::from(format!("theme-{}", mode.label())))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if selected { tokens.accent } else { tokens.line })
                    .bg(if selected {
                        tokens.accent
                    } else {
                        tokens.pane_card
                    })
                    .text_xs()
                    .text_color(if selected {
                        tokens.on_accent
                    } else {
                        tokens.ink_primary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.theme = mode;
                        cx.notify();
                    }))
                    .child(mode.label()),
            );
        }

        div()
            .h(px(48.0))
            .px(px(16.0))
            .flex()
            .items_center()
            .justify_between()
            .bg(tokens.pane_sidebar)
            .border_b_1()
            .border_color(tokens.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(MatrixSphereElement::new(
                        "brand-sphere",
                        self.sphere_mode,
                        24.0,
                        self.theme,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.ink_primary)
                            .child("TIMBRE"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child("FLAC 24/48"),
                    ),
            )
            .child(controls)
    }

    fn render_sphere_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        let mut strip = div().flex().flex_col().gap(px(4.0));
        for mode in SphereMode::ALL {
            let active = self.sphere_mode == mode;
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("sphere-mode-{}", mode.id())))
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(2.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .bg(if active {
                        tokens.active_fill
                    } else {
                        gpui::transparent_black()
                    })
                    .border_l_2()
                    .border_color(if active {
                        tokens.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sphere_mode = mode;
                        cx.notify();
                    }))
                    .child(MatrixSphereElement::new(
                        SharedString::from(format!("mini-{}", mode.id())),
                        mode,
                        18.0,
                        self.theme,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if active {
                                tokens.ink_primary
                            } else {
                                tokens.ink_secondary
                            })
                            .child(mode.label()),
                    ),
            );
        }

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
                    .child(MatrixSphereElement::new(
                        "hero-sphere",
                        self.sphere_mode,
                        64.0,
                        self.theme,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .child(self.sphere_mode.label()),
                    ),
            )
            .child(strip)
    }

    fn render_transport_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(
                div()
                    .id("play-toggle")
                    .w(px(76.0))
                    .h(px(32.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(tokens.accent)
                    .text_xs()
                    .text_color(tokens.on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
                    .child(if self.playing { "Pause" } else { "Play" }),
            )
            .child(
                div()
                    .id("restart-btn")
                    .px(px(10.0))
                    .h(px(32.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_card)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(tokens.ink_primary)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, _cx| {
                        this.clock.seek_ms(0);
                    }))
                    .child("Restart"),
            )
            .child(div().flex_1().child(ScrubberElement::new(
                "scrubber",
                Arc::clone(&self.clock),
                self.theme,
            )))
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child("Space: Play/Pause | Click any lyric line to seek"),
            )
    }
}

impl Render for SpikeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = (self.theme == ThemeMode::Song).then(|| self.active_palette());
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
                    .child(AmbientGradientElement::new(
                        "ambient-bg",
                        self.theme,
                        palette,
                    )),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_top_bar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .child(self.render_sphere_panel(cx))
                            .child(div().flex_1().h_full().px(px(48.0)).py(px(24.0)).child(
                                SpringLyricsElement::new(
                                    "living-lyrics",
                                    1,
                                    Arc::clone(&self.lyrics),
                                    Arc::clone(&self.clock),
                                    self.theme,
                                ),
                            )),
                    )
                    .child(self.render_transport_bar(cx)),
            )
    }
}

/// Launch the interactive Round 5 GPUI desktop rendering spike.
pub fn run_spike() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1120.0), px(740.0)), cx);
        let _ = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            |_window, cx| cx.new(SpikeView::new),
        );
        cx.activate(true);
    });
}
