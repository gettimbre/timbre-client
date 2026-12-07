//! Focused TLS TOFU certificate trust dialog modal extracted from `recovery.rs`.

use crate::app::TimbreApp;
use crate::app::state::{PendingTlsPrompt, format_fingerprint_hex};
use crate::app::widgets::{popover_shadow, primary_icon_button, secondary_button};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{AnyView, Context, div, prelude::*, px};
use timbre_client_core::RecoveryAction;

impl TimbreApp {
    pub(crate) fn render_tls_dialog(
        &self,
        prompt: &PendingTlsPrompt,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fp = format_fingerprint_hex(&prompt.mismatch.observed_sha256);
        let prev_fp = prompt
            .mismatch
            .previous_sha256
            .as_deref()
            .map(format_fingerprint_hex);

        div()
            .id("tls-dialog-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.62))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .w(px(500.0))
                    .p(px(24.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(tokens.surface_line)
                    .bg(tokens.pane_popover)
                    .shadow(popover_shadow(self.state.theme))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                AnyView::from(self.recovery_tls_sphere.clone())
                                    .cached(cached_fixed(36.0, 36.0)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(tokens.ink_primary)
                                            .child(prompt.dialog.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(tokens.ink_secondary)
                                            .child(prompt.mismatch.host_port.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child(if prompt.dialog.is_rotation {
                                "This server presented a different TLS certificate than the one previously trusted. Verify this fingerprint before trusting."
                            } else {
                                "This local server uses a self-signed certificate. Pin its SHA-256 fingerprint to trust future connections."
                            }),
                    )
                    .child(fingerprint_box("SHA-256 fingerprint", fp, true, tokens))
                    .when_some(prev_fp, |col, old| {
                        col.child(fingerprint_box(
                            "Previously trusted fingerprint",
                            old,
                            false,
                            tokens,
                        ))
                    })
                    .child(Self::render_tls_dialog_actions(tokens, cx)),
            )
    }

    fn render_tls_dialog_actions(tokens: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                secondary_button("tls-cancel", "Cancel", false, tokens).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.action_handle_recovery(&RecoveryAction::Cancel, window, cx);
                    },
                )),
            )
            .child(
                primary_icon_button("tls-trust", Icon::Shield, "Trust this server", tokens)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_handle_recovery(&RecoveryAction::TrustServer, window, cx);
                    })),
            )
    }
}

fn fingerprint_box(
    label: &'static str,
    value: String,
    primary: bool,
    tokens: &ThemeTokens,
) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(tokens.control_fill)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_xs().text_color(tokens.ink_faint).child(label))
        .child(
            div()
                .text_xs()
                .text_color(if primary {
                    tokens.ink_primary
                } else {
                    tokens.ink_secondary
                })
                .child(value),
        )
}
