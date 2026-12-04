//! Audio output device and ReplayGain settings popover.

use crate::app::TimbreApp;
use crate::app::widgets::secondary_button;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use timbre_client_kernel::ReplayGainMode;

impl TimbreApp {
    pub(crate) fn render_settings_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let rg_row = self.render_replay_gain_row(tokens, cx);
        let dev_list = self.render_output_device_list(tokens, cx);

        div()
            .id("settings-popover")
            .occlude()
            .absolute()
            .bottom(px(84.0))
            .left(px(16.0))
            .w(px(340.0))
            .p(px(16.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_transport)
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
                            .text_color(tokens.ink_primary)
                            .child("Audio Output & Loudness"),
                    )
                    .child(
                        secondary_button("set-close", "Close", false, tokens)
                            .h(px(24.0))
                            .px(px(8.0))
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
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child("ReplayGain"),
                    )
                    .child(rg_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child("Output Device"),
                    )
                    .child(dev_list),
            )
    }

    fn render_replay_gain_row(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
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
                .h(px(28.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_replay_gain(mode, cx);
                })),
            );
        }
        rg_row.into_any_element()
    }

    fn render_output_device_list(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let selected_dev = self.state.selected_output_device_id.clone();
        let mut dev_list = div().flex().flex_col().gap(px(4.0)).child(
            secondary_button(
                "set-dev-default",
                "OS Default Output",
                selected_dev.is_none(),
                tokens,
            )
            .w_full()
            .h(px(30.0))
            .justify_start()
            .on_click(cx.listener(|this, _, _, cx| {
                this.action_switch_output_device(None, cx);
            })),
        );

        for (idx, dev) in self.state.output_devices.iter().enumerate() {
            let is_sel = selected_dev.as_deref() == Some(dev.id.as_str());
            let dev_id = dev.id.clone();
            let label = format!("{} ({} Hz)", dev.name, dev.default_sample_rate);
            dev_list = dev_list.child(
                secondary_button(
                    SharedString::from(format!("set-dev-{idx}")),
                    label,
                    is_sel,
                    tokens,
                )
                .w_full()
                .h(px(30.0))
                .justify_start()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_switch_output_device(Some(dev_id.clone()), cx);
                })),
            );
        }
        dev_list.into_any_element()
    }
}
