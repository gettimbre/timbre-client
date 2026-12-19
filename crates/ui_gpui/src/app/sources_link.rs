//! Inline OAuth, device-code, and token-paste link card rendered inside
//! `Route::Sources`.

use crate::app::TimbreApp;
use crate::app::state::ActiveLinkFlow;
use crate::app::state::format_meta::shorten_middle;
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, secondary_button,
    secondary_icon_button, with_tnum,
};
use crate::app::widgets_links::{linked_text, opens_link, url_link};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, prelude::*};
use std::time::Instant;
use timbre_client_kernel::{LinkStart, ProviderHealth, ProviderStatus};

impl TimbreApp {
    pub(crate) fn render_link_flow_card(
        &self,
        flow: &ActiveLinkFlow,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let copied = flow.copied_until.is_some_and(|until| until > now);
        let step_content = match &flow.start {
            LinkStart::OAuthUrl { url, .. } => self.render_oauth_link_step(url, copied, tokens, cx),
            LinkStart::DeviceCode {
                verification_url,
                user_code,
                ..
            } => render_device_code_step(verification_url, user_code, copied, tokens, cx),
            LinkStart::TokenPrompt { instructions } => {
                self.render_token_prompt_step(instructions, tokens)
            }
        };

        let confirm_label = if flow.submitting {
            "Connecting..."
        } else if matches!(flow.start, LinkStart::DeviceCode { .. }) {
            "Verify & Connect"
        } else {
            "Complete"
        };

        let mut submit_btn = primary_button("src-link-submit", confirm_label, tokens);
        if flow.submitting {
            submit_btn = submit_btn.opacity(0.60).cursor_default();
        } else {
            submit_btn = submit_btn
                .on_click(cx.listener(|this, _, _, cx| this.action_complete_provider_link(cx)));
        }

        div()
            .w_full()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(tokens.surface_line)
            .shadow(popover_shadow(self.state.theme))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(format!("Connect {}", flow.display_name)),
                    )
                    .child(
                        borderless_icon_button(
                            "src-link-close",
                            Icon::Close,
                            13.0,
                            28.0,
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.action_cancel_provider_link(cx);
                        })),
                    ),
            )
            .child(step_content)
            .when_some(flow.error.as_ref(), |col, err| {
                col.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(tokens.heart_active.opacity(0.11))
                        .border_1()
                        .border_color(tokens.heart_active.opacity(0.28))
                        .text_size(px(12.0))
                        .text_color(tokens.heart_active)
                        .child(err.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pt(px(2.0))
                    .child(submit_btn)
                    .child(
                        secondary_button("src-link-cancel", "Cancel", false, tokens).on_click(
                            cx.listener(|this, _, _, cx| this.action_cancel_provider_link(cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_oauth_link_step(
        &self,
        url: &str,
        copied: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open_url = url.to_owned();
        let copy_url = url.to_owned();
        let copy_btn = if copied {
            secondary_icon_button("src-copy-oauth", Icon::Check, "Copied", true, tokens)
        } else {
            secondary_button("src-copy-oauth", "Copy URL", false, tokens)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_secondary)
                    .child("Authorize in your browser, then paste the returned code below."),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(opens_link(
                        secondary_button("src-open-oauth", "Open in browser", false, tokens),
                        &open_url,
                    ))
                    .child(url_link("src-oauth-url", url, 12.0, tokens))
                    .child(copy_btn.on_click(cx.listener(move |this, _, _, cx| {
                        this.action_copy_link_value(copy_url.clone(), cx);
                    }))),
            )
            .child(self.provider_link_input.clone())
            .into_any_element()
    }

    fn render_token_prompt_step(&self, instructions: &str, tokens: &ThemeTokens) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(linked_text(
                "src-link-instr",
                instructions,
                12.5,
                tokens.ink_secondary,
                tokens,
            ))
            .child(self.provider_link_input.clone())
            .into_any_element()
    }
}

fn render_device_code_step(
    verification_url: &str,
    user_code: &str,
    copied: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let open_url = verification_url.to_owned();
    let copy_code = user_code.to_owned();
    let copy_btn = if copied {
        secondary_icon_button("src-copy-dev", Icon::Check, "Copied", true, tokens)
    } else {
        secondary_button("src-copy-dev", "Copy code", false, tokens)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.ink_secondary)
                .child("Enter this code on the verification page, then click Verify."),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(
                    with_tnum(
                        div()
                            .h(px(36.0))
                            .px(px(14.0))
                            .rounded(px(8.0))
                            .bg(tokens.control_fill)
                            .border_1()
                            .border_color(tokens.surface_line)
                            .flex()
                            .items_center()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary),
                    )
                    .child(user_code.to_owned()),
                )
                .child(opens_link(
                    secondary_button("src-open-dev", "Open verification page", false, tokens),
                    &open_url,
                ))
                .child(url_link("src-dev-url", verification_url, 12.0, tokens))
                .child(copy_btn.on_click(cx.listener(move |this, _, _, cx| {
                    this.action_copy_link_value(copy_code.clone(), cx);
                }))),
        )
        .into_any_element()
}

pub(crate) fn provider_account_summary(provider: &ProviderStatus) -> String {
    if !provider.auth_kind.requires_account() {
        "No account required".to_owned()
    } else if provider.account_linked {
        match provider.account_display.as_deref().map(str::trim) {
            Some(l) if !l.is_empty() => format!("Connected as {}", shorten_middle(l, 18)),
            _ => "Account connected".to_owned(),
        }
    } else {
        "Account not connected".to_owned()
    }
}

pub(crate) fn provider_health_pill(health: ProviderHealth, tokens: &ThemeTokens) -> AnyElement {
    let (dot_color, label) = match health {
        ProviderHealth::Ready => (hsla(0.39, 0.62, 0.48, 1.0), "Ready"),
        ProviderHealth::Starting => (hsla(0.11, 0.85, 0.56, 1.0), "Starting"),
        ProviderHealth::Degraded => (hsla(0.11, 0.85, 0.56, 1.0), "Degraded"),
        ProviderHealth::Failed => (tokens.heart_active, "Offline"),
        ProviderHealth::Disabled => (tokens.ink_faint, "Disabled"),
    };
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .w(px(11.0))
                .h(px(11.0))
                .rounded(px(6.0))
                .bg(dot_color.opacity(0.20))
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(dot_color)),
        )
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.ink_secondary)
                .child(label),
        )
        .into_any_element()
}

pub(crate) fn muted_hint(label: &'static str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .py(px(10.0))
        .text_size(px(12.5))
        .text_color(tokens.ink_faint)
        .child(label)
        .into_any_element()
}
