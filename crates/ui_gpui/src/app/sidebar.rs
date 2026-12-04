//! Fixed `210px` left translucent navigation sidebar with live cached
//! `MatrixSphereElement`, `2px` vertical left accent ticks, sync/scan triggers,
//! audio settings toggle, and sign out.

use crate::app::TimbreApp;
use crate::app::state::NavSection;
use crate::app::widgets::secondary_button;
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fixed;
use gpui::{AnyElement, AnyView, Context, SharedString, div, prelude::*, px};
use std::sync::Arc;

impl TimbreApp {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let header = self.render_sidebar_header(tokens);
        let nav_list = self.render_sidebar_nav(tokens, cx);
        let footer = self.render_sidebar_footer(tokens, cx);

        div()
            .w(px(210.0))
            .flex_shrink_0()
            .h_full()
            .bg(tokens.pane_sidebar)
            .border_r_1()
            .border_color(tokens.line)
            .flex()
            .flex_col()
            .child(header)
            .child(div().h(px(10.0)))
            .child(nav_list)
            .child(footer)
    }

    fn render_sidebar_header(&self, tokens: ThemeTokens) -> AnyElement {
        let server_label = self
            .state
            .connected_server
            .as_ref()
            .map_or_else(|| "Offline".to_owned(), |s| s.name.clone());
        let mode_subtitle = if self.state.offline_mode {
            format!("Offline ({} saved)", self.state.offline_track_ids.len())
        } else if self.state.busy_scanning {
            "Scanning library...".to_owned()
        } else if self.state.busy_syncing {
            "Syncing catalog...".to_owned()
        } else {
            self.state
                .connected_server
                .as_ref()
                .and_then(|s| s.username.clone())
                .unwrap_or_else(|| "Connected".to_owned())
        };

        div()
            .px(px(14.0))
            .py(px(14.0))
            .border_b_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(AnyView::from(self.brand_sphere.clone()).cached(cached_fixed(24.0, 24.0)))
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
                            .truncate()
                            .child(server_label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .truncate()
                            .child(mode_subtitle),
                    ),
            )
            .into_any_element()
    }

    fn render_sidebar_nav(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut nav_list = div().flex_1().flex().flex_col().gap(px(2.0)).px(px(10.0));
        for section in NavSection::ALL {
            let active = self.state.nav == section && self.state.full_page_recovery.is_none();
            nav_list = nav_list.child(
                div()
                    .id(SharedString::from(format!("nav-{}", section.label())))
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_l_2()
                    .border_color(if active {
                        tokens.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if active {
                        tokens.active_fill
                    } else {
                        gpui::transparent_black()
                    })
                    .text_xs()
                    .text_color(if active {
                        tokens.ink_primary
                    } else {
                        tokens.ink_secondary
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.nav = section;
                        this.state.full_page_recovery = None;
                        this.state.grid_showing_detail = false;
                        if section == NavSection::Search {
                            let handle = this.search_input.read(cx).focus_handle().clone();
                            handle.focus(window);
                        } else {
                            this.focus.focus(window);
                        }
                        this.sync_leaf_views(cx);
                        cx.notify();
                    }))
                    .child(section.label())
                    .when(section == NavSection::Search, |row| {
                        row.child(div().text_xs().text_color(tokens.ink_faint).child("Ctrl+K"))
                    }),
            );
        }
        nav_list.into_any_element()
    }

    fn render_sidebar_footer(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let sync_label = if self.state.busy_syncing {
            "Syncing..."
        } else if self.state.offline_mode {
            "Offline"
        } else {
            "Sync"
        };
        let scan_label = if self.state.busy_scanning {
            "Scanning..."
        } else {
            "Scan"
        };

        div()
            .p(px(10.0))
            .border_t_1()
            .border_color(tokens.line)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when(!self.state.offline_mode, |col| {
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            secondary_button("sidebar-sync", sync_label, false, tokens)
                                .flex_1()
                                .h(px(28.0))
                                .on_click(cx.listener(|this, _, _, cx| this.action_sync_now(cx))),
                        )
                        .child(
                            secondary_button("sidebar-scan", scan_label, false, tokens)
                                .flex_1()
                                .h(px(28.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.action_trigger_scan(false, cx);
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        secondary_button(
                            "sidebar-settings",
                            "Audio",
                            self.state.settings_open,
                            tokens,
                        )
                        .flex_1()
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.settings_open = !this.state.settings_open;
                            if this.state.settings_open {
                                let host = Arc::clone(&this.host);
                                cx.spawn(async move |this, cx| {
                                    let res = cx
                                        .background_executor()
                                        .spawn(async move { host.list_output_devices() })
                                        .await;
                                    if let Ok(devs) = res {
                                        let _ = this.update(cx, |app, cx| {
                                            app.state.output_devices = devs;
                                            cx.notify();
                                        });
                                    }
                                })
                                .detach();
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        secondary_button("sidebar-logout", "Sign out", false, tokens)
                            .flex_1()
                            .h(px(28.0))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.action_logout(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
