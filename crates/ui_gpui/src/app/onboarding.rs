//! Lumina Stage open Acrylic glass onboarding: `76px` sphere, `42px` title,
//! unified `460px` frosted server URL capsule with inline `Check` and `Connect`
//! controls, matching `44px` credential box, auth mode toggle, and saved chips.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::widgets::secondary_button;
use crate::app::window_chrome::render_frameless_topbar;
use crate::host::SavedServer;
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{
    AnyElement, AnyView, Context, FontWeight, MouseButton, SharedString, Window, div, prelude::*,
    px,
};
use timbre_client_kernel::AuthMode;

impl TimbreApp {
    pub(crate) fn render_onboarding(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let auth_mode = self.state.onboarding_auth_mode;
        let saved = self.state.saved_servers.clone();
        let status_msg = self.state.onboarding_status.clone();

        let mut center = div()
            .w(px(460.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(16.0))
            .child(self.render_onboarding_brand(&tokens))
            .child(self.render_onboarding_url_capsule(window, &tokens, cx))
            .when(auth_mode != AuthMode::Forwarded, |col| {
                col.child(self.render_onboarding_credential_box(window, &tokens, cx))
            })
            .child(self.render_auth_mode_row(&tokens, cx))
            .when_some(status_msg, |col, msg| {
                col.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .border_1()
                        .border_color(tokens.line)
                        .bg(tokens.pane_card)
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .text_center()
                        .child(msg),
                )
            });

        if !saved.is_empty() {
            center = center.child(render_saved_servers(&saved, &tokens, cx));
        }

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(render_frameless_topbar(None, &tokens))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(28.0))
                    .pb(px(44.0))
                    .child(center),
            )
    }

    fn render_onboarding_brand(&self, tokens: &ThemeTokens) -> AnyElement {
        div()
            .pb(px(4.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(AnyView::from(self.onboarding_sphere.clone()).cached(cached_fixed(76.0, 76.0)))
            .child(
                div()
                    .pt(px(2.0))
                    .text_size(px(42.0))
                    .line_height(px(46.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink_primary)
                    .child("Timbre"),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_secondary)
                    .child("Connect to your music server"),
            )
            .into_any_element()
    }

    fn render_onboarding_url_capsule(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.server_url_input.read(cx).is_focused(window);
        let focus_handle = self.server_url_input.read(cx).focus_handle().clone();
        let connect_label = if self.state.busy_connecting {
            "Connecting"
        } else {
            "Connect"
        };

        div()
            .w_full()
            .h(px(50.0))
            .pl(px(14.0))
            .pr(px(7.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if focused {
                tokens.accent
            } else {
                tokens.line_hi
            })
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_handle.focus(window);
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.server_url_input.clone()),
            )
            .child(
                div()
                    .id("probe-btn")
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_subtle)
                    .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_probe_server(cx)))
                    .child("Check"),
            )
            .child(
                div()
                    .id("connect-btn")
                    .h(px(36.0))
                    .px(px(15.0))
                    .rounded(px(8.0))
                    .bg(tokens.cta_background())
                    .hover(|s| s.opacity(0.92))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_connect_onboarding(cx)))
                    .child(connect_label)
                    .child(icon(Icon::ArrowRight, 13.0, tokens.on_accent)),
            )
            .into_any_element()
    }

    fn render_onboarding_credential_box(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.credential_input.read(cx).is_focused(window);
        let focus_handle = self.credential_input.read(cx).focus_handle().clone();

        div()
            .w_full()
            .h(px(44.0))
            .px(px(14.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if focused {
                tokens.accent
            } else {
                tokens.line_hi
            })
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_handle.focus(window);
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.credential_input.clone()),
            )
            .into_any_element()
    }

    fn render_auth_mode_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let auth_mode = self.state.onboarding_auth_mode;
        let show_forwarded = auth_mode == AuthMode::Forwarded
            || self
                .state
                .probed_caps
                .as_ref()
                .is_some_and(|c| c.auth_modes.contains(&AuthMode::Forwarded));

        let mut mode_row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0));
        for mode in [AuthMode::ApiKey, AuthMode::Bearer, AuthMode::Forwarded] {
            if mode == AuthMode::Forwarded && !show_forwarded {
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
                .px(px(10.0))
                .rounded(px(8.0))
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
}

fn render_saved_servers(
    saved: &[SavedServer],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut chips = div()
        .w_full()
        .pt(px(2.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(8.0));

    for srv in saved {
        let id_conn = srv.server_id.clone();
        let id_off = srv.server_id.clone();
        let host_label = srv
            .base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_owned();
        let display = if host_label.is_empty() {
            srv.name.clone()
        } else {
            host_label
        };

        chips = chips.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "saved-go-{}",
                            srv.server_id.as_str()
                        )))
                        .max_w(px(240.0))
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(tokens.line)
                        .bg(tokens.pane_card)
                        .hover(|s| {
                            s.bg(tokens.hover_fill)
                                .border_color(tokens.line_hi)
                                .text_color(tokens.ink_primary)
                        })
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_connect_saved(id_conn.clone(), cx);
                        }))
                        .child_ellipsis(display),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "saved-off-{}",
                            srv.server_id.as_str()
                        )))
                        .h(px(30.0))
                        .px(px(9.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(tokens.line)
                        .bg(tokens.pane_subtle)
                        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
                        .flex()
                        .items_center()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_faint)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_connect_offline(id_off.clone(), cx);
                        }))
                        .child("Offline"),
                ),
        );
    }
    chips.into_any_element()
}
