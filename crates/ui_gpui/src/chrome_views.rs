//! Cached sibling chrome views (top bar controls, 12-mode sphere selector,
//! transport buttons) that skip layout/paint on animation frames via
//! `AnyView::cached(...)`.

use crate::spike_data::PALETTE_PRESETS;
use crate::theme::tokens_for;
use gpui::{Context, Render, SharedString, Window, div, prelude::*, px};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{SphereMode, ThemeMode};

/// Callback receiving a typed UI selection plus GPUI `App` context.
pub(crate) type SelectCallback<T> = Arc<dyn Fn(T, &mut gpui::App) + Send + Sync>;
/// Zero-argument button callback receiving GPUI `App` context.
pub(crate) type ActionCallback = Arc<dyn Fn(&mut gpui::App) + Send + Sync>;

/// Cached sibling view for top-bar branding labels, palette chips, and theme switcher.
pub(crate) struct TopBarControlsView {
    pub(crate) theme: ThemeMode,
    pub(crate) palette_idx: usize,
    pub(crate) on_theme: SelectCallback<ThemeMode>,
    pub(crate) on_palette: SelectCallback<usize>,
    pub(crate) renders: Arc<AtomicU64>,
}

impl Render for TopBarControlsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let tokens = tokens_for(self.theme);
        let mut controls = div().flex().items_center().gap(px(6.0));
        if self.theme == ThemeMode::Song {
            for (idx, preset) in PALETTE_PRESETS.iter().enumerate() {
                let selected = idx == self.palette_idx;
                let cb = Arc::clone(&self.on_palette);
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
                        .on_click(move |_, _, cx| cb(idx, cx))
                        .child(preset.name),
                );
            }
        }
        for mode in ThemeMode::ALL {
            let selected = self.theme == mode;
            let cb = Arc::clone(&self.on_theme);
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
                    .on_click(move |_, _, cx| cb(mode, cx))
                    .child(mode.label()),
            );
        }

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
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
}

/// Cached sibling view for the 12-mode sphere selector strip.
pub(crate) struct SphereSelectorView {
    pub(crate) theme: ThemeMode,
    pub(crate) selected: SphereMode,
    pub(crate) on_select: SelectCallback<SphereMode>,
    pub(crate) renders: Arc<AtomicU64>,
}

impl Render for SphereSelectorView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let tokens = tokens_for(self.theme);
        let mut strip = div().size_full().flex().flex_col().gap(px(4.0));
        for mode in SphereMode::ALL {
            let active = self.selected == mode;
            let cb = Arc::clone(&self.on_select);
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
                    .on_click(move |_, _, cx| cb(mode, cx))
                    .child(div().w(px(6.0)).h(px(6.0)).rounded(px(1.0)).bg(if active {
                        tokens.accent
                    } else {
                        tokens.ink_faint
                    }))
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
        strip
    }
}

/// Cached sibling view for Play/Pause and Restart transport buttons.
pub(crate) struct TransportButtonsView {
    pub(crate) theme: ThemeMode,
    pub(crate) playing: bool,
    pub(crate) on_toggle_play: ActionCallback,
    pub(crate) on_restart: ActionCallback,
    pub(crate) renders: Arc<AtomicU64>,
}

impl Render for TransportButtonsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let tokens = tokens_for(self.theme);
        let toggle = Arc::clone(&self.on_toggle_play);
        let restart = Arc::clone(&self.on_restart);
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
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
                    .on_click(move |_, _, cx| toggle(cx))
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
                    .on_click(move |_, _, cx| restart(cx))
                    .child("Restart"),
            )
    }
}
