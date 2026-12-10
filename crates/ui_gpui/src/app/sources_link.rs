//! Inline OAuth, device-code, and token-paste link card rendered inside
//! `Route::Sources`.

use crate::app::TimbreApp;
use crate::app::state::ActiveLinkFlow;
use crate::app::widgets::{primary_button, secondary_button};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, ClipboardItem, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_kernel::LinkStart;

impl TimbreApp {
    pub(crate) fn render_link_flow_card(
        &self,
        flow: &ActiveLinkFlow,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step_content = match &flow.start {
            LinkStart::OAuthUrl { url, .. } => self.render_oauth_link_step(url, tokens),
            LinkStart::DeviceCode {
                verification_url,
                user_code,
                ..
            } => render_device_code_step(verification_url, user_code, tokens),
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

        div()
            .w_full()
            .p(px(16.0))
            .rounded(px(10.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(tokens.surface_line)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child(format!("Connect {}", flow.display_name)),
            )
            .child(step_content)
            .when_some(flow.error.as_ref(), |col, err| {
                col.child(
                    div()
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
                    .child(
                        primary_button("src-link-submit", confirm_label, tokens).on_click(
                            cx.listener(|this, _, _, cx| this.action_complete_provider_link(cx)),
                        ),
                    )
                    .child(
                        secondary_button("src-link-cancel", "Cancel", false, tokens).on_click(
                            cx.listener(|this, _, _, cx| this.action_cancel_provider_link(cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_oauth_link_step(&self, url: &str, tokens: &ThemeTokens) -> AnyElement {
        let open_url = url.to_owned();
        let copy_url = url.to_owned();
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
                    .child(
                        secondary_button("src-open-oauth", "Open in browser", false, tokens)
                            .on_click(move |_, _, cx| cx.open_url(&open_url)),
                    )
                    .child(
                        secondary_button("src-copy-oauth", "Copy URL", false, tokens).on_click(
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                            },
                        ),
                    ),
            )
            .child(self.provider_link_input.clone())
            .into_any_element()
    }

    fn render_token_prompt_step(&self, instructions: &str, tokens: &ThemeTokens) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_secondary)
                    .child(instructions.to_owned()),
            )
            .child(self.provider_link_input.clone())
            .into_any_element()
    }
}

fn render_device_code_step(
    verification_url: &str,
    user_code: &str,
    tokens: &ThemeTokens,
) -> AnyElement {
    let open_url = verification_url.to_owned();
    let copy_code = user_code.to_owned();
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
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(tokens.control_fill)
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.ink_primary)
                        .child(user_code.to_owned()),
                )
                .child(
                    secondary_button("src-open-dev", "Open verification page", false, tokens)
                        .on_click(move |_, _, cx| cx.open_url(&open_url)),
                )
                .child(
                    secondary_button("src-copy-dev", "Copy code", false, tokens).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_code.clone()));
                        },
                    ),
                ),
        )
        .into_any_element()
}

pub(crate) fn source_capability_pill(label: &'static str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .bg(tokens.active_fill)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_faint)
        .child(SharedString::new_static(label))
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
