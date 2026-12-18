//! Clean `360px` onboarding form floating on the ambient Acrylic shell with
//! `56px` sphere, `"Timbre"` `28px` title, labeled `40px` `control_fill` fields,
//! solid full-width `"Connect"` button, and text auth-mode link.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::window_chrome::render_frameless_topbar;
use crate::brand_mark::brand_mark;
use crate::host::SavedServer;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, MouseButton, Window, div, prelude::*};
use timbre_client_kernel::AuthMode;

impl TimbreApp {
    pub(crate) fn render_onboarding(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let auth_mode = self.state.connection.onboarding_auth_mode;
        let saved = &self.state.connection.saved_servers;
        let status_msg = self.state.connection.onboarding_status.clone();
        let connect_label = if self.state.connection.busy_connecting {
            "Connecting..."
        } else {
            "Connect"
        };

        let mut center = div()
            .w(px(360.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .child(Self::render_onboarding_brand(tokens))
            .child(self.render_onboarding_server_field(window, tokens, cx))
            .when(auth_mode != AuthMode::Forwarded, |col| {
                col.child(self.render_onboarding_credential_field(window, tokens, cx))
            })
            .child(
                div()
                    .id("connect-btn")
                    .w_full()
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .bg(tokens.accent)
                    .hover(|s| s.opacity(0.90))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_connect_onboarding(cx)))
                    .child(connect_label),
            )
            .child(self.render_auth_mode_link(tokens, cx))
            .child(self.render_local_mode_section(tokens, cx))
            .when_some(status_msg, |col, msg| {
                col.child(
                    div()
                        .w_full()
                        .pt(px(2.0))
                        .text_size(px(12.0))
                        .text_color(tokens.ink_secondary)
                        .text_center()
                        .child(msg),
                )
            });

        if !saved.is_empty() {
            center = center.child(render_saved_servers(saved, tokens, cx));
        }

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(render_frameless_topbar(None, tokens, cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(24.0))
                    .pb(px(36.0))
                    .child(center),
            )
    }

    fn render_onboarding_brand(tokens: &ThemeTokens) -> AnyElement {
        div()
            .pb(px(6.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(brand_mark(56.0, tokens))
            .child(
                div()
                    .pt(px(2.0))
                    .text_size(px(28.0))
                    .line_height(px(32.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child("Timbre"),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(tokens.ink_secondary)
                    .child("Connect to your music server"),
            )
            .into_any_element()
    }

    fn render_onboarding_server_field(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.server_url_input.read(cx).is_focused(window);
        let focus_handle = self.server_url_input.read(cx).focus_handle().clone();

        labeled_field(
            "Server",
            focused,
            tokens,
            focus_handle,
            self.server_url_input.clone().into_any_element(),
        )
    }

    fn render_onboarding_credential_field(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.credential_input.read(cx).is_focused(window);
        let focus_handle = self.credential_input.read(cx).focus_handle().clone();
        let label = match self.state.connection.onboarding_auth_mode {
            AuthMode::Bearer => "Bearer token",
            _ => "Device key",
        };

        labeled_field(
            label,
            focused,
            tokens,
            focus_handle,
            self.credential_input.clone().into_any_element(),
        )
    }

    fn render_auth_mode_link(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let (label, next_mode) = match self.state.connection.onboarding_auth_mode {
            AuthMode::ApiKey => ("Use a bearer token instead", AuthMode::Bearer),
            AuthMode::Bearer | AuthMode::Forwarded => {
                ("Use a device key instead", AuthMode::ApiKey)
            }
        };

        div()
            .id("auth-mode-switch")
            .py(px(2.0))
            .text_size(px(12.5))
            .text_color(tokens.ink_secondary)
            .hover(|s| s.text_color(tokens.ink_primary))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.connection.onboarding_auth_mode = next_mode;
                let ph = match next_mode {
                    AuthMode::ApiKey => "Device key (tbk_...)",
                    AuthMode::Bearer => "Bearer access token",
                    AuthMode::Forwarded => "Forwarded proxy session",
                };
                this.credential_input.update(cx, |input, cx| {
                    input.configure(ph, next_mode != AuthMode::Forwarded, cx);
                });
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    }

    fn render_local_mode_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local_label = if self.state.connection.busy_connecting {
            "Starting local server..."
        } else {
            "Use locally (no server needed)"
        };
        div()
            .w_full()
            .pt(px(4.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().flex_1().h(px(1.0)).bg(tokens.surface_line))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.ink_faint)
                            .child("or"),
                    )
                    .child(div().flex_1().h(px(1.0)).bg(tokens.surface_line)),
            )
            .child(
                div()
                    .id("use-locally-btn")
                    .w_full()
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .bg(tokens.control_fill)
                    .border_1()
                    .border_color(tokens.surface_line)
                    .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_primary)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_connect_local(cx)))
                    .child(local_label),
            )
            .into_any_element()
    }

    pub(crate) fn action_connect_local(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.busy_connecting {
            return;
        }
        self.state.connection.busy_connecting = true;
        self.state.connection.onboarding_status =
            Some("Starting local Timbre server...".to_owned());
        self.state.bump_session_epoch();
        self.sync_leaf_views(cx);
        cx.notify();

        self.spawn_scoped(
            |host| host.connect_local(),
            |app, res, cx| {
                app.state.connection.busy_connecting = false;
                match res {
                    Ok(session) => app.on_connected_session(session, cx),
                    Err(err) => {
                        app.state.connection.onboarding_status = Some(err.public_message);
                    }
                }
                app.sync_leaf_views(cx);
                cx.notify();
            },
            cx,
        );
    }
}

fn labeled_field(
    label: &'static str,
    focused: bool,
    tokens: &ThemeTokens,
    focus_handle: gpui::FocusHandle,
    input_el: AnyElement,
) -> AnyElement {
    let mut box_el = div()
        .w_full()
        .h(px(40.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(tokens.control_fill)
        .flex()
        .items_center()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            focus_handle.focus(window, cx);
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(div().flex_1().min_w(px(0.0)).child(input_el));

    if focused {
        box_el = box_el.border_1().border_color(tokens.accent.opacity(0.55));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.ink_secondary)
                .child(label),
        )
        .child(box_el)
        .into_any_element()
}

fn render_saved_servers(
    saved: &[SavedServer],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut chips = div()
        .w_full()
        .pt(px(4.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(8.0));

    for (idx, srv) in saved.iter().enumerate() {
        let id_conn = srv.server_id.clone();
        let id_off = srv.server_id.clone();
        let host_label = srv
            .base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_owned();
        let display =
            if srv.server_id.as_str() == crate::host::LOCAL_SERVER_ID || host_label.is_empty() {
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
                        .id(("saved-go", idx))
                        .max_w(px(220.0))
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(8.0))
                        .bg(tokens.control_fill)
                        .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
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
                        .id(("saved-off", idx))
                        .h(px(30.0))
                        .px(px(9.0))
                        .rounded(px(8.0))
                        .bg(tokens.control_fill)
                        .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
                        .flex()
                        .items_center()
                        .text_size(px(11.5))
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
