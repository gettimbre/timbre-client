//! Elevated Settings popover with segmented `Appearance` (`Pure`, `Aura`, `Light`)
//! and `ReplayGain` tracks, scrollable `Output device` selector, and `Updates`.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
pub(super) use crate::app::settings_parts::{section_label, segment_item, segmented_track};
use crate::app::widgets::{borderless_icon_button, popover_shadow};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, ElementId, FontWeight, MouseButton, SharedString, div, hsla, prelude::*,
};
use timbre_client_kernel::{ReplayGainMode, ThemeMode};

const fn theme_display_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Mono => "Pure",
        ThemeMode::Song => "Aura",
        ThemeMode::Light => "Light",
    }
}

impl TimbreApp {
    pub(crate) fn render_settings_popover(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let border_col = if self.state.theme == ThemeMode::Light {
            tokens.surface_line
        } else {
            hsla(0.0, 0.0, 1.0, 0.08)
        };
        let card = div()
            .id("settings-popover")
            .occlude()
            .w_full()
            .max_h_full()
            .pt(px(18.0))
            .px(px(18.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(border_col)
            .bg(tokens.pane_popover)
            .shadow(popover_shadow(self.state.theme))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child("Settings"),
                    )
                    .child(
                        borderless_icon_button("set-close", Icon::Close, 14.0, 28.0, false, tokens)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_settings(Some(false), Some(window), cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("settings-sections")
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(self.render_settings_sections(tokens, cx)),
            );
        // Bounded by the window, so a long list scrolls instead of leaving
        // through the top edge.
        let card = div()
            .absolute()
            .top(px(48.0))
            .bottom(px(128.0))
            .left(px(16.0))
            .w(px(356.0))
            .flex()
            .flex_col()
            .justify_end()
            .child(card);

        div()
            .id("settings-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_settings(Some(false), Some(window), cx);
                }),
            )
            .child(card)
    }

    fn render_settings_sections(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> gpui::Div {
        let appearance_row = self.render_appearance_row(tokens, cx);
        let rg_row = self.render_replay_gain_row(tokens, cx);
        let motion_row = self.render_motion_row(tokens, cx);
        let lyrics_motion = self.render_lyrics_motion_section(tokens, cx);
        let autoplay = self.render_autoplay_section(tokens, cx);
        let dev_list = self.render_output_device_list(tokens, cx);
        let updates = self.render_updates_section(tokens, cx);
        let scale = self.render_scale_section(tokens, cx);
        let diagnostics = self.render_diagnostics_section(tokens, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .pb(px(18.0))
            .child(labeled("Appearance", appearance_row, tokens))
            .child(scale)
            .child(labeled("ReplayGain", rg_row, tokens))
            .child(labeled("Motion", motion_row, tokens))
            .child(lyrics_motion)
            .child(autoplay)
            .child(labeled("Output device", dev_list, tokens))
            .child(updates)
            .child(diagnostics)
    }

    fn render_appearance_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut track = segmented_track(tokens);
        for (idx, mode) in ThemeMode::ALL.into_iter().enumerate() {
            track = track.child(
                segment_item(
                    ("set-theme", idx),
                    theme_display_label(mode),
                    self.state.theme == mode,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_theme(mode, cx);
                })),
            );
        }
        track.into_any_element()
    }

    fn render_replay_gain_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let active_rg = self.playback.replay_gain();
        let mut track = segmented_track(tokens);
        for (idx, mode) in ReplayGainMode::ALL.into_iter().enumerate() {
            track = track.child(
                segment_item(
                    ("set-rg", idx),
                    mode.label(),
                    active_rg == mode,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_replay_gain(mode, cx);
                })),
            );
        }
        track.into_any_element()
    }

    fn render_motion_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let reduce = self.state.reduce_motion;
        segmented_track(tokens)
            .child(
                segment_item(
                    ("set-motion", 0usize),
                    "Standard",
                    !reduce,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.action_set_reduce_motion(false, cx);
                })),
            )
            .child(
                segment_item(
                    ("set-motion", 1usize),
                    "Reduced",
                    reduce,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.action_set_reduce_motion(true, cx);
                })),
            )
            .into_any_element()
    }

    fn render_output_device_list(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.state.playback.output_devices.is_empty() {
            return div()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(8.0))
                .bg(tokens.control_fill)
                .text_xs()
                .text_color(tokens.ink_secondary)
                .child("No audio output devices found")
                .into_any_element();
        }

        let selected_dev = self.state.playback.selected_output_device_id.as_deref();
        let mut dev_list = div()
            .id("set-dev-scroll")
            .track_scroll(&self.settings_devices_scroll)
            .w_full()
            .max_h(px(150.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                device_row_button(
                    "set-dev-default",
                    "OS Default Output",
                    None,
                    selected_dev.is_none(),
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.action_switch_output_device(None, cx);
                })),
            );

        for (idx, dev) in self.state.playback.output_devices.iter().enumerate() {
            let is_sel = selected_dev == Some(dev.id.as_str());
            let dev_id = dev.id.clone();
            let rate = format_sample_rate_khz(dev.default_sample_rate);
            dev_list = dev_list.child(
                device_row_button(
                    ("set-dev", idx),
                    dev.name.clone(),
                    Some(rate),
                    is_sel,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_switch_output_device(Some(dev_id.clone()), cx);
                })),
            );
        }
        smooth_scroll_div(
            &self.settings_devices_scroll,
            &self.smooth_scrolls.settings_devices,
            self.state.reduce_motion,
            dev_list,
        )
    }
}

fn labeled(label: &'static str, control: AnyElement, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_label(label, tokens))
        .child(control)
}

fn format_sample_rate_khz(hz: u32) -> String {
    if hz.is_multiple_of(1_000) {
        format!("{} kHz", hz / 1_000)
    } else if hz >= 1_000 {
        format!("{}.{} kHz", hz / 1_000, (hz % 1_000) / 100)
    } else {
        format!("{hz} Hz")
    }
}

fn device_row_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    trailing: Option<String>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let fg = if selected {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    let active_bg = tokens.active_fill;
    let hover_bg = tokens.hover_fill;
    let leading = div()
        .w(px(14.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when(selected, |slot| {
            slot.child(icon(Icon::Check, 13.0, tokens.accent))
        });

    div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .flex_shrink_0()
        .px(px(10.0))
        .rounded(px(8.0))
        .overflow_hidden()
        .bg(if selected {
            active_bg
        } else {
            gpui::transparent_black()
        })
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if selected { active_bg } else { hover_bg })
                .text_color(tokens.ink_primary)
        })
        .child(leading)
        .child(div().flex_1().min_w(px(0.0)).child_ellipsis(label.into()))
        .when_some(trailing, |row, rate| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
                    .child(rate),
            )
        })
}
