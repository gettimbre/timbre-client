//! Setup wizard sign-in card: waiting states for the loopback, device-code,
//! and login-window flows, plus the paste step.

use crate::app::TimbreApp;
use crate::app::sources_setup::inline_note;
use crate::app::state::sources_setup::{AuthFlow, AuthFlowKind};
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, secondary_button,
    secondary_icon_button, with_tnum,
};
use crate::app::widgets_links::{linked_text, opens_link, url_link};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use std::time::{Duration, Instant};

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

fn text(s: impl Into<String>, tokens: &ThemeTokens) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(tokens.ink_secondary)
        .child(s.into())
        .into_any_element()
}

fn waiting(label: String, tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .w(px(7.0))
                .h(px(7.0))
                .rounded(px(4.0))
                .bg(tokens.accent),
        )
        .child(with_tnum(div().text_size(px(12.0)).text_color(tokens.ink_faint)).child(label))
        .into_any_element()
}

impl TimbreApp {
    pub(crate) fn render_auth_flow_card(
        &self,
        flow: &AuthFlow,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = self.render_flow_body(flow, now, tokens, cx);
        let pid = flow.provider_id.clone();
        let mut footer = div().flex().items_center().gap(px(8.0)).child(
            secondary_button("auth-cancel", "Cancel", false, tokens)
                .on_click(cx.listener(|this, _, _, cx| this.action_cancel_sign_in(cx))),
        );
        if !flow.kind.needs_input() {
            footer = footer.child(
                secondary_button("auth-manual", "Paste manually", false, tokens).on_click(
                    cx.listener(move |this, _, _, cx| this.action_paste_manually(&pid, cx)),
                ),
            );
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
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(format!("Sign in to {}", flow.display_name)),
                    )
                    .child(
                        borderless_icon_button(
                            "auth-close",
                            Icon::Close,
                            13.0,
                            28.0,
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.action_cancel_sign_in(cx))),
                    ),
            )
            .child(body)
            .when_some(flow.error.clone(), |col, err| {
                col.child(inline_note("auth-err", &err, true, tokens))
            })
            .child(footer)
            .into_any_element()
    }

    fn render_flow_body(
        &self,
        flow: &AuthFlow,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let elapsed = clock(now.saturating_duration_since(flow.started_at));
        let copied = flow.copied_until.is_some_and(|t| t > now);
        let body: AnyElement = match &flow.kind {
            AuthFlowKind::Starting => waiting("Starting sign-in...".to_owned(), tokens),
            AuthFlowKind::Loopback { url } => {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(text(
                        "Finish signing in in your browser. Timbre picks up the answer by itself.",
                        tokens,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                opens_link(secondary_button("auth-reopen", "Open again", false, tokens), url),
                            )
                            .child(url_link("auth-loopback-url", url, 12.0, tokens)),
                    )
                    .child(waiting(format!("Waiting for the browser  {elapsed}"), tokens))
                    .into_any_element()
            }
            AuthFlowKind::Device {
                verification_url,
                user_code,
                expires_at,
            } => {
                let left = clock(expires_at.saturating_duration_since(now));
                let status = format!("Waiting for confirmation  {elapsed}  -  code expires in {left}");
                device_body(verification_url, user_code, copied, status, tokens, cx)
            }
            AuthFlowKind::Window {
                login_url,
                instructions,
            } => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(text(
                    "A sign-in window is open. Sign in there; it closes by itself when Timbre has what it needs.",
                    tokens,
                ))
                .child(url_link("auth-window-url", login_url, 12.0, tokens))
                .when(!instructions.is_empty(), |d| {
                    d.child(linked_text("auth-instr", instructions, 12.5, tokens.ink_secondary, tokens))
                })
                .child(waiting(format!("Waiting for sign-in  {elapsed}"), tokens))
                .child(render_sso_hint(&flow.provider_id, tokens, cx))
                .into_any_element(),
            AuthFlowKind::BrowserPaste {
                login_url,
                instructions,
            } => {
                let url = login_url.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                opens_link(secondary_icon_button(
                                    "auth-browser",
                                    Icon::ArrowRight,
                                    "Open in Browser",
                                    false,
                                    tokens,
                                ), &url),
                            )
                            .child(url_link("auth-login-url", login_url, 12.0, tokens)),
                    )
                    .when(!instructions.is_empty(), |d| {
                        d.child(linked_text("auth-instr", instructions, 12.5, tokens.ink_secondary, tokens))
                    })
                    .child(self.render_paste_row(flow.submitting, tokens, cx))
                    .into_any_element()
            }
            AuthFlowKind::Paste {
                instructions,
                help_url,
                ..
            } => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(linked_text("auth-instr", instructions, 12.5, tokens.ink_secondary, tokens))
                .when_some(help_url.as_deref(), |d, url| d.child(where_to_get(url, tokens)))
                .child(self.render_paste_row(flow.submitting, tokens, cx))
                .into_any_element(),
        };
        body
    }

    fn render_paste_row(
        &self,
        submitting: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut connect = primary_button(
            "auth-submit",
            if submitting {
                "Connecting..."
            } else {
                "Connect"
            },
            tokens,
        );
        connect = if submitting {
            connect.opacity(0.6).cursor_default()
        } else {
            connect.on_click(cx.listener(|this, _, _, cx| this.action_submit_pasted_secret(cx)))
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.provider_link_input.clone()),
            )
            .child(connect)
            .into_any_element()
    }
}

fn device_body(
    verification_url: &str,
    user_code: &str,
    copied: bool,
    status: String,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let code = user_code.to_owned();
    let copy = if copied {
        secondary_icon_button("auth-copy", Icon::Check, "Copied", true, tokens)
    } else {
        secondary_button("auth-copy", "Copy code", false, tokens)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(text(
            "Enter this code on the page that opened. It is already in your clipboard.",
            tokens,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(
                    with_tnum(
                        div()
                            .h(px(48.0))
                            .px(px(18.0))
                            .rounded(px(10.0))
                            .bg(tokens.control_fill)
                            .border_1()
                            .border_color(tokens.surface_line)
                            .flex()
                            .items_center()
                            .font_family("Cascadia Mono")
                            .text_size(px(24.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary),
                    )
                    .child(user_code.to_owned()),
                )
                .child(copy.on_click(cx.listener(move |this, _, _, cx| {
                    this.action_copy_setup_value(code.clone(), cx);
                })))
                .child(opens_link(
                    secondary_button("auth-open", "Open page", false, tokens),
                    verification_url,
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.0))
                .text_color(tokens.ink_faint)
                .child("Page:")
                .child(url_link("auth-device-url", verification_url, 12.0, tokens)),
        )
        .child(waiting(status, tokens))
        .into_any_element()
}

fn where_to_get(url: &str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .text_color(tokens.ink_faint)
        .child("Where to get it:")
        .child(url_link("auth-help-url", url, 12.0, tokens))
        .into_any_element()
}

/// Automated browser windows get refused by some single sign-on pages;
/// the way out is the user's own browser plus the paste step.
fn render_sso_hint(
    provider_id: &str,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let pid = provider_id.to_owned();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.ink_faint)
                .child(
                    "Google or another single sign-on blocked here? Sign in in your usual browser and paste the cookie or token.",
                ),
        )
        .child(
            secondary_button("auth-own-browser", "Use my browser", false, tokens).on_click(
                cx.listener(move |this, _, _, cx| this.action_paste_manually(&pid, cx)),
            ),
        )
        .into_any_element()
}
