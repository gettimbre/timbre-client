//! Fixed `210px` left translucent navigation sidebar with live cached
//! `MatrixSphereElement`, SVG nav icons, `2px` vertical left accent ticks,
//! Pinned/Quick Access albums, and compact borderless bottom utility icons.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{NavSection, format_track_count};
use crate::app::widgets::{active_row_tick, borderless_icon_button};
use crate::icons::{Icon, icon};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fixed;
use gpui::{AnyElement, AnyView, Context, FontWeight, SharedString, div, prelude::*, px};
use std::sync::Arc;
use timbre_client_kernel::Album;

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
        let tokens = tokens_for(self.state.theme);
        let header = self.render_sidebar_header(&tokens);
        let nav_list = self.render_sidebar_nav(&tokens, cx);
        let pinned = self.render_sidebar_pinned(&tokens, cx);
        let footer = self.render_sidebar_footer(&tokens, cx);

        div()
            .w(px(210.0))
            .flex_shrink_0()
            .h_full()
            .bg(tokens.pane_sidebar)
            .border_r_1()
            .border_color(tokens.line)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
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
            .px(px(16.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        AnyView::from(self.brand_sphere.clone()).cached(cached_fixed(24.0, 24.0)),
                    )
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child("Timbre"),
                    ),
            )
            .when_some(status_badge, |row, label| {
                row.child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_faint)
                        .child(label),
                )
            })
            .into_any_element()
    }

    fn render_sidebar_nav(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut nav_list = div().flex().flex_col().gap(px(2.0)).px(px(10.0));
        for section in NavSection::ALL {
            let active = self.state.nav == section && self.state.full_page_recovery.is_none();
            let (fg, bg, weight) = if active {
                (tokens.ink_primary, tokens.active_fill, FontWeight::SEMIBOLD)
            } else {
                (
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
                    .rounded(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(bg)
                    .text_size(px(13.5))
                    .font_weight(weight)
                    .text_color(fg)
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
                    .child(active_row_tick(34.0, active, tokens))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .min_w(px(0.0))
                            .child(icon(section.icon(), 16.0, fg))
                            .child(section.label()),
                    )
                    .when(section == NavSection::Search, |row| {
                        row.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(tokens.ink_faint)
                                .child("Ctrl+K"),
                        )
                    }),
            );
        }
        nav_list.into_any_element()
    }

    fn render_sidebar_pinned(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (heading, albums): (&'static str, Vec<Album>) = if self.state.favorite_albums.is_empty()
        {
            (
                "QUICK ACCESS",
                self.state.albums.iter().take(4).cloned().collect(),
            )
        } else {
            (
                "PINNED",
                self.state.favorite_albums.iter().take(4).cloned().collect(),
            )
        };

        let mut section = div()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .pt(px(16.0))
            .px(px(10.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        if albums.is_empty() {
            return section.into_any_element();
        }
        section = section.child(
            div()
                .px(px(10.0))
                .pb(px(4.0))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_faint)
                .child(heading),
        );
        for (idx, album) in albums.into_iter().enumerate() {
            section = section.child(self.render_pinned_album_row(idx, &album, tokens, cx));
        }
        section.into_any_element()
    }

    fn render_pinned_album_row(
        &mut self,
        idx: usize,
        album: &Album,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active = self.state.nav == NavSection::Albums
            && self.state.selected_album_id.as_ref() == Some(&album.id);
        let art = self.cover_image(album.cover_art_id.as_ref(), false, cx);
        let aid = album.id.clone();
        let sub = if album.display_artist.trim().is_empty() {
            format_track_count(usize::try_from(album.song_count).unwrap_or(0))
        } else {
            album.display_artist.clone()
        };

        div()
            .id(SharedString::from(format!("side-pin-{idx}")))
            .relative()
            .w_full()
            .h(px(44.0))
            .px(px(10.0))
            .rounded(px(2.0))
            .bg(if active {
                tokens.active_fill
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(tokens.hover_fill))
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.state.nav = NavSection::Albums;
                this.state.full_page_recovery = None;
                this.state.grid_showing_detail = true;
                this.focus.focus(window);
                this.action_select_album(aid.clone(), cx);
                cx.notify();
            }))
            .child(active_row_tick(44.0, active, tokens))
            .child(render_cover_box(
                art,
                album.id.as_str(),
                &album.name,
                32.0,
                2.0,
                false,
                theme,
                tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(album.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            )
            .into_any_element()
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
            .px(px(12.0))
            .py(px(10.0))
            .border_t_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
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
                        26.0,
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
                        26.0,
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
                26.0,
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
            borderless_icon_button("sidebar-logout", Icon::Logout, 14.0, 26.0, false, tokens)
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
