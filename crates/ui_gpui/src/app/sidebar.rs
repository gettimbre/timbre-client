//! Borderless `232px` left sidebar sitting directly on the ambient Acrylic
//! shell with `MatrixSphereElement`, `control_fill` Search trigger, nav list,
//! `Pinned` quick access, and compact footer utility icons.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::NavSection;
use crate::app::widgets::borderless_icon_button;
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{
    AnyElement, AnyView, Context, FontWeight, SharedString, WindowControlArea, div, hsla,
    prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::ThemeMode;

const SIDEBAR_NAV: [NavSection; 6] = [
    NavSection::Albums,
    NavSection::Tracks,
    NavSection::Artists,
    NavSection::Folders,
    NavSection::Favorites,
    NavSection::Playlists,
];

impl NavSection {
    fn icon(self) -> Icon {
        match self {
            Self::Search => Icon::Search,
            Self::Albums => Icon::Albums,
            Self::Artists => Icon::Artists,
            Self::Tracks => Icon::Tracks,
            Self::Folders => Icon::Folders,
            Self::Favorites => Icon::Heart,
            Self::Playlists => Icon::Playlists,
        }
    }
}

impl TimbreApp {
    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.theme_tokens(cx);
        let header = self.render_sidebar_header(&tokens);
        let search_trigger = self.render_sidebar_search_trigger(&tokens, cx);
        let nav_list = self.render_sidebar_nav(&tokens, cx);
        let pinned = self.render_sidebar_pinned(&tokens, cx);
        let footer = self.render_sidebar_footer(&tokens, cx);

        div()
            .w(px(232.0))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(search_trigger)
            .child(nav_list)
            .child(pinned)
            .child(footer)
            .into_any_element()
    }

    fn render_sidebar_header(&self, tokens: &ThemeTokens) -> AnyElement {
        let status_badge = match (
            self.state.offline_mode,
            self.state.busy_scanning,
            self.state.busy_syncing,
        ) {
            (true, _, _) => Some("Offline"),
            (_, true, _) => Some("Scanning"),
            (_, _, true) => Some("Syncing"),
            _ => None,
        };

        div()
            .h(px(48.0))
            .px(px(18.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        AnyView::from(self.brand_sphere.clone()).cached(cached_fixed(22.0, 22.0)),
                    )
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child("Timbre"),
                    ),
            )
            .when_some(status_badge, |row, label| {
                row.child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_faint)
                        .child(label),
                )
            })
            .into_any_element()
    }

    fn render_sidebar_search_trigger(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active =
            self.state.nav == NavSection::Search && self.state.full_page_recovery.is_none();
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
                        this.state.nav = NavSection::Search;
                        this.state.full_page_recovery = None;
                        this.state.album_detail_open = false;
                        this.state.grid_showing_detail = false;
                        let handle = this.search_input.read(cx).focus_handle().clone();
                        handle.focus(window);
                        this.sync_leaf_views(cx);
                        cx.notify();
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

    fn render_sidebar_nav(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut nav_list = div().flex().flex_col().gap(px(2.0)).px(px(14.0));
        for section in SIDEBAR_NAV {
            let active = self.state.nav == section && self.state.full_page_recovery.is_none();
            let (fg, icon_fg, bg, weight) = if active {
                (
                    tokens.ink_primary,
                    tokens.accent,
                    tokens.active_fill,
                    FontWeight::SEMIBOLD,
                )
            } else {
                (
                    tokens.ink_secondary,
                    tokens.ink_secondary,
                    gpui::transparent_black(),
                    FontWeight::MEDIUM,
                )
            };
            nav_list = nav_list.child(
                div()
                    .id(SharedString::from(format!("nav-{}", section.label())))
                    .relative()
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .bg(bg)
                    .text_size(px(13.5))
                    .font_weight(weight)
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if active {
                            tokens.active_fill
                        } else {
                            tokens.hover_fill
                        })
                        .text_color(tokens.ink_primary)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.nav = section;
                        this.state.full_page_recovery = None;
                        this.state.album_detail_open = false;
                        this.state.grid_showing_detail = false;
                        this.focus.focus(window);
                        this.sync_leaf_views(cx);
                        cx.notify();
                    }))
                    .when(active, |pill| {
                        pill.child(
                            div()
                                .absolute()
                                .left(px(4.0))
                                .top(px(9.0))
                                .w(px(3.0))
                                .h(px(16.0))
                                .rounded(px(2.0))
                                .bg(tokens.accent),
                        )
                    })
                    .child(icon(section.icon(), 16.0, icon_fg))
                    .child(section.label()),
            );
        }
        nav_list.into_any_element()
    }

    fn render_sidebar_footer(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let user_label = self
            .state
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
        let mut row = div().flex_shrink_0().flex().items_center().gap(px(2.0));
        if !self.state.offline_mode {
            row = row
                .child(
                    borderless_icon_button(
                        "sidebar-sync",
                        Icon::Refresh,
                        14.0,
                        28.0,
                        self.state.busy_syncing,
                        tokens,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.action_sync_now(cx))),
                )
                .child(
                    borderless_icon_button(
                        "sidebar-scan",
                        Icon::Scan,
                        14.0,
                        28.0,
                        self.state.busy_scanning,
                        tokens,
                    )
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
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.settings_open = !this.state.settings_open;
                if this.state.settings_open {
                    spawn_device_refresh(this, cx);
                }
                cx.notify();
            })),
        )
        .child(
            borderless_icon_button("sidebar-logout", Icon::Logout, 14.0, 28.0, false, tokens)
                .on_click(cx.listener(|this, _, window, cx| this.action_logout(window, cx))),
        )
        .into_any_element()
    }
}

fn spawn_device_refresh(app: &TimbreApp, cx: &mut Context<TimbreApp>) {
    let host = Arc::clone(&app.host);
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
