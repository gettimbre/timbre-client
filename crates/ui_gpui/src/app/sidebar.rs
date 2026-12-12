//! Borderless `232px` left sidebar sitting directly on the ambient Acrylic
//! shell with `MatrixSphereElement`, `control_fill` Search trigger, nav list,
//! `Pinned` quick access, and compact footer utility icons.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::Route;
use crate::app::tooltip::TipExt;
use crate::app::widgets::borderless_icon_button;
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, WindowControlArea, canvas, div, hsla, prelude::*, px};
use std::rc::Rc;
use timbre_client_kernel::ThemeMode;

impl TimbreApp {
    pub(crate) fn render_sidebar(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = self.render_sidebar_header(tokens, cx);
        let search_trigger = self.render_sidebar_search_trigger(tokens, cx);
        let nav_list = self.render_sidebar_nav(tokens, cx);
        let pinned = self.render_sidebar_pinned(tokens, cx);
        let footer = self.render_sidebar_footer(tokens, cx);
        let probe_slot = Rc::clone(&self.sidebar_nav_probe);
        let origin_probe = canvas(
            move |bounds, _, _| {
                let mut probe = probe_slot.get();
                probe.pane_origin_x = f32::from(bounds.origin.x);
                probe.pane_origin_y = f32::from(bounds.origin.y);
                probe_slot.set(probe);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(origin_probe)
            .child(header)
            .child(search_trigger)
            .child(nav_list)
            .child(pinned)
            .child(footer)
            .into_any_element()
    }

    fn render_sidebar_header(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let offline_server_id = self
            .state
            .connection
            .offline_mode
            .then(|| {
                self.state
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
            })
            .flatten();
        let status_badge = match (
            self.state.connection.offline_mode,
            self.state.connection.busy_scanning,
            self.state.connection.busy_syncing,
        ) {
            (true, _, _) => None,
            (_, true, _) => Some("Scanning"),
            (_, _, true) => Some("Syncing"),
            _ => None,
        };

        let right_badge: Option<AnyElement> = if let Some(server_id) = offline_server_id {
            Some(
                div()
                    .id("sidebar-reconnect-online")
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(tokens.control_fill)
                    .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_connect_saved(server_id.clone(), cx);
                    }))
                    .child("Reconnect")
                    .into_any_element(),
            )
        } else {
            status_badge.map(|label| {
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_faint)
                    .child(label)
                    .into_any_element()
            })
        };

        div()
            .h(px(48.0))
            .px(px(18.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .occlude()
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    // Empty 22x22 placeholder; the live brand SphereView sits
                    // above this slot as a root-level sibling in window_chrome.
                    .child(div().w(px(22.0)).h(px(22.0)).flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child("Timbre"),
                    ),
            )
            .when_some(right_badge, gpui::ParentElement::child)
            .into_any_element()
    }

    fn render_sidebar_search_trigger(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.state.route == Route::Search && self.state.recovery.full_page.is_none();
        let query = self.state.search_query.trim();
        let placeholder_text = if query.is_empty() {
            "Search...".to_owned()
        } else {
            query.to_owned()
        };

        let is_light = self.state.theme == ThemeMode::Light;
        let rest_bg = if is_light {
            tokens.control_fill
        } else {
            hsla(0.0, 0.0, 0.0, 0.24)
        };
        let hover_bg = if is_light {
            tokens.active_fill
        } else {
            hsla(0.0, 0.0, 0.0, 0.34)
        };

        div()
            .px(px(14.0))
            .pb(px(12.0))
            .flex_shrink_0()
            .child(
                div()
                    .id("sidebar-search-trigger")
                    .w_full()
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .bg(if active { tokens.active_fill } else { rest_bg })
                    .hover(move |s| s.bg(if active { tokens.active_fill } else { hover_bg }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate(Route::Search, Some(window), cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon(Icon::Search, 14.0, tokens.ink_secondary))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(13.0))
                                    .text_color(if query.is_empty() {
                                        tokens.ink_faint
                                    } else {
                                        tokens.ink_primary
                                    })
                                    .child_ellipsis(placeholder_text),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.5))
                            .text_color(tokens.ink_faint)
                            .child("Ctrl+K"),
                    ),
            )
            .into_any_element()
    }

    fn render_sidebar_footer(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let user_label = self
            .state
            .connection
            .connected_server
            .as_ref()
            .and_then(|s| s.username.as_deref().or(Some(s.name.as_str())))
            .unwrap_or("Offline")
            .to_owned();

        div()
            .px(px(14.0))
            .py(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .pl(px(4.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(user_label),
            )
            .child(self.render_sidebar_utility_icons(tokens, cx))
            .into_any_element()
    }

    fn render_sidebar_utility_icons(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let mut row = div().flex_shrink_0().flex().items_center().gap(px(2.0));
        if let Some(server_id) = self
            .state
            .connection
            .offline_mode
            .then(|| {
                self.state
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
            })
            .flatten()
        {
            row = row.child(
                borderless_icon_button(
                    "sidebar-go-online",
                    Icon::Refresh,
                    14.0,
                    28.0,
                    self.state.connection.busy_connecting,
                    tokens,
                )
                .tip("Reconnect to server", theme)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_connect_saved(server_id.clone(), cx);
                })),
            );
        } else if !self.state.connection.offline_mode {
            row = row
                .child(
                    borderless_icon_button(
                        "sidebar-sync",
                        Icon::Refresh,
                        14.0,
                        28.0,
                        self.state.connection.busy_syncing,
                        tokens,
                    )
                    .tip("Sync library", theme)
                    .on_click(cx.listener(|this, _, _, cx| this.action_sync_now(cx))),
                )
                .child(
                    borderless_icon_button(
                        "sidebar-scan",
                        Icon::Scan,
                        14.0,
                        28.0,
                        self.state.connection.busy_scanning,
                        tokens,
                    )
                    .tip("Scan server folders", theme)
                    .on_click(cx.listener(|this, _, _, cx| this.action_trigger_scan(false, cx))),
                );
        }
        row.child(
            borderless_icon_button(
                "sidebar-settings",
                Icon::Sliders,
                14.0,
                28.0,
                self.state.settings_open,
                tokens,
            )
            .tip("Settings (Ctrl+,)", theme)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_settings(None, Some(window), cx);
            })),
        )
        .child(
            borderless_icon_button("sidebar-logout", Icon::Logout, 14.0, 28.0, false, tokens)
                .tip("Sign out", theme)
                .on_click(cx.listener(|this, _, window, cx| this.action_logout(window, cx))),
        )
        .into_any_element()
    }
}
