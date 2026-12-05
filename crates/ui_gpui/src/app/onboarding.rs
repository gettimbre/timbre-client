//! Round 5 flat monochrome onboarding view: server URL discovery, auto-selected
//! Device Key / Bearer auth input, saved servers quick-connect, and offline mode.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::widgets::{primary_button, secondary_button, secondary_icon_button};
use crate::host::SavedServer;
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fixed;
use gpui::{AnyElement, AnyView, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_kernel::AuthMode;

impl TimbreApp {
    pub(crate) fn render_onboarding(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let auth_mode = self.state.onboarding_auth_mode;
        let saved = self.state.saved_servers.clone();
        let status_msg = self.state.onboarding_status.clone();
        let mode_row = self.render_auth_mode_row(&tokens, cx);

        let mut card = div()
            .w(px(460.0))
            .p(px(28.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_sidebar)
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.render_onboarding_brand(&tokens))
            .child(self.render_onboarding_url_row(&tokens, cx))
            .child(mode_row)
            .when(auth_mode != AuthMode::Forwarded, |col| {
                let cred_label = match auth_mode {
                    AuthMode::ApiKey => "Device Key",
                    AuthMode::Bearer => "Bearer Token",
                    AuthMode::Forwarded => "",
                };
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_secondary)
                                .child(cred_label),
                        )
                        .child(self.credential_input.clone()),
                )
            })
            .when_some(status_msg, |col, msg| {
                col.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(tokens.line)
                        .bg(tokens.pane_card)
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .child(msg),
                )
            })
            .child(
                primary_button(
                    "connect-btn",
                    if self.state.busy_connecting {
                        "Connecting..."
                    } else {
                        "Connect"
                    },
                    &tokens,
                )
                .w_full()
                .h(px(36.0))
                .on_click(cx.listener(|this, _, _, cx| this.action_connect_onboarding(cx))),
            );

        if !saved.is_empty() {
            card = card.child(render_saved_servers(&saved, &tokens, cx));
        }

        div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(card)
    }

    fn render_onboarding_url_row(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child("Server URL"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(self.server_url_input.clone()))
                    .child(
                        secondary_icon_button("probe-btn", Icon::Search, "Discover", false, tokens)
                            .h(px(36.0))
                            .on_click(cx.listener(|this, _, _, cx| this.action_probe_server(cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_auth_mode_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let auth_mode = self.state.onboarding_auth_mode;
        let probed_modes = self.state.probed_caps.as_ref().map_or_else(
            || vec![AuthMode::ApiKey, AuthMode::Bearer],
            |c| c.auth_modes.clone(),
        );

        let mut mode_row = div().flex().items_center().gap(px(6.0));
        for mode in [AuthMode::ApiKey, AuthMode::Bearer, AuthMode::Forwarded] {
            if !probed_modes.contains(&mode) && mode == AuthMode::Forwarded {
                continue;
            }
            let selected = auth_mode == mode;
            let label = match mode {
                AuthMode::ApiKey => "Device Key",
                AuthMode::Bearer => "Bearer Token",
                AuthMode::Forwarded => "Forwarded",
            };
            mode_row = mode_row.child(
                secondary_button(
                    SharedString::from(format!("auth-mode-{label}")),
                    label,
                    selected,
                    tokens,
                )
                .h(px(28.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.onboarding_auth_mode = mode;
                    let ph = match mode {
                        AuthMode::ApiKey => "Device key (tbk_...)",
                        AuthMode::Bearer => "Bearer access token",
                        AuthMode::Forwarded => "Forwarded proxy session (no key needed)",
                    };
                    this.credential_input.update(cx, |input, cx| {
                        input.configure(ph, mode != AuthMode::Forwarded, cx);
                    });
                    cx.notify();
                })),
            );
        }
        mode_row.into_any_element()
    }

    fn render_onboarding_brand(&self, tokens: &ThemeTokens) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(AnyView::from(self.onboarding_sphere.clone()).cached(cached_fixed(56.0, 56.0)))
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink_primary)
                    .child("Timbre"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child("Connect to a Timbre music server"),
            )
            .into_any_element()
    }
}

fn render_saved_servers(
    saved: &[SavedServer],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut list = div()
        .pt(px(12.0))
        .border_t_1()
        .border_color(tokens.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child("Saved servers"),
        );

    for srv in saved {
        let id_conn = srv.server_id.clone();
        let id_off = srv.server_id.clone();
        let sub = match &srv.username {
            Some(user) => format!("{user} - {}", srv.base_url),
            None => srv.base_url.clone(),
        };
        list = list.child(
            div()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(2.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_primary)
                                .child_ellipsis(srv.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_faint)
                                .child_ellipsis(sub),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            secondary_button(
                                SharedString::from(format!("saved-off-{}", srv.server_id.as_str())),
                                "Offline",
                                false,
                                tokens,
                            )
                            .h(px(28.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.action_connect_offline(id_off.clone(), cx);
                                },
                            )),
                        )
                        .child(
                            primary_button(
                                SharedString::from(format!("saved-go-{}", srv.server_id.as_str())),
                                "Connect",
                                tokens,
                            )
                            .h(px(28.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.action_connect_saved(id_conn.clone(), cx);
                                },
                            )),
                        ),
                ),
        );
    }
    list.into_any_element()
}
