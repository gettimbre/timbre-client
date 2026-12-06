//! Elevated opaque Audio Output & Loudness popover with click-outside
//! dismissal, bounded scrollable device list, and explicit empty-hardware reporting.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::widgets::{borderless_icon_button, popover_shadow, secondary_button};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, MouseButton, SharedString, div, prelude::*, px};
use timbre_client_kernel::ReplayGainMode;

impl TimbreApp {
    pub(crate) fn render_settings_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let rg_row = self.render_replay_gain_row(&tokens, cx);
        let dev_list = self.render_output_device_list(&tokens, cx);

        let card = div()
            .id("settings-popover")
            .occlude()
            .absolute()
            .bottom(px(82.0))
            .left(px(16.0))
            .w(px(356.0))
            .p(px(18.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_popover)
            .shadow(popover_shadow(self.state.theme))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child("Audio Output & Loudness"),
                    )
                    .child(
                        borderless_icon_button(
                            "set-close",
                            Icon::Close,
                            14.0,
                            24.0,
                            false,
                            &tokens,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.state.settings_open = false;
                            this.focus.focus(window);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label("REPLAYGAIN", &tokens))
                    .child(rg_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label("OUTPUT DEVICE", &tokens))
                    .child(dev_list),
            );

        div()
            .id("settings-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.state.settings_open = false;
                    this.focus.focus(window);
                    cx.notify();
                }),
            )
            .child(card)
    }

    fn render_replay_gain_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let active_rg = self.playback.replay_gain();
        let mut rg_row = div().flex().items_center().gap(px(6.0));
        for mode in ReplayGainMode::ALL {
            rg_row = rg_row.child(
                secondary_button(
                    SharedString::from(format!("set-rg-{}", mode.as_str())),
                    mode.label(),
                    active_rg == mode,
                    tokens,
                )
                .flex_1()
                .h(px(30.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_replay_gain(mode, cx);
                })),
            );
        }
        rg_row.into_any_element()
    }

    fn render_output_device_list(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.state.output_devices.is_empty() {
            return div()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .text_xs()
                .text_color(tokens.ink_secondary)
                .child("No audio output devices found")
                .into_any_element();
        }

        let selected_dev = self.state.selected_output_device_id.clone();
        let mut dev_list = div()
            .id("set-dev-scroll")
            .w_full()
            .max_h(px(220.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                device_row_button(
                    "set-dev-default",
                    "OS Default Output",
                    selected_dev.is_none(),
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.action_switch_output_device(None, cx);
                })),
            );

        for (idx, dev) in self.state.output_devices.iter().enumerate() {
            let is_sel = selected_dev.as_deref() == Some(dev.id.as_str());
            let dev_id = dev.id.clone();
            let label = format!("{} ({} Hz)", dev.name, dev.default_sample_rate);
            dev_list = dev_list.child(
                device_row_button(
                    SharedString::from(format!("set-dev-{idx}")),
                    label,
                    is_sel,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_switch_output_device(Some(dev_id.clone()), cx);
                })),
            );
        }
        dev_list.into_any_element()
    }
}

fn section_label(title: &'static str, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_faint)
        .child(title)
}

fn device_row_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let fg = if selected {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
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
        .id(id.into())
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(9.0))
        .overflow_hidden()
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
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(leading)
        .child(div().flex_1().min_w(px(0.0)).child_ellipsis(label.into()))
}
