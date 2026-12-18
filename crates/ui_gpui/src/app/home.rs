//! `Home` ("Radio & Mixes") stage showing one horizontally scrollable shelf
//! per provider with native stations and generated playlists.

use crate::app::TimbreApp;
use crate::app::home_card::section_error_text;
use crate::app::source_chips::render_source_badge;
use crate::app::state::Route;
use crate::app::state::home::{HomeLoad, HomeState};
use crate::app::surface::card_page_header;
use crate::app::widgets::{empty_stage, secondary_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{MixSection, RecoveryKind};

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl TimbreApp {
    /// Load stored SQLite sections immediately on first frame and refresh from
    /// the network when missing or older than 10 minutes.
    pub(crate) fn ensure_home_loaded(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.offline_mode {
            return;
        }
        if !self.state.home.loaded_stored {
            self.state.home.loaded_stored = true;
            let seq = self.state.home.feed_seq;
            self.spawn_scoped(
                |host| host.stored_mixes(),
                move |app, res, cx| {
                    if let Ok(feed) = res
                        && app.state.home.apply_stored(seq, feed)
                    {
                        cx.notify();
                    }
                    if app.state.home.is_stale(now_epoch_ms()) {
                        app.action_refresh_home(cx);
                    }
                },
                cx,
            );
            return;
        }
        if self.state.home.is_stale(now_epoch_ms()) && self.state.home.load != HomeLoad::Refreshing
        {
            self.action_refresh_home(cx);
        }
    }

    /// Fetch fresh sections from `GET /api/v1/mixes`, hiding Home on `404`.
    pub(crate) fn action_refresh_home(&mut self, cx: &mut Context<Self>) {
        if self.state.home.load == HomeLoad::Refreshing || self.state.connection.offline_mode {
            return;
        }
        self.state.home.load = HomeLoad::Refreshing;
        let seq = self.state.home.feed_seq;
        cx.notify();
        self.spawn_scoped(
            |host| host.refresh_mixes(),
            move |app, res, cx| {
                if app.state.home.feed_seq != seq {
                    if app.state.route == Route::Home {
                        app.ensure_home_loaded(cx);
                    }
                    return;
                }
                match res {
                    Ok(sections) => {
                        app.state.home.apply_fresh(sections, now_epoch_ms());
                    }
                    Err(err) => {
                        app.state.home.load = HomeLoad::Failed;
                        if err.http_status == Some(404) || err.recovery == RecoveryKind::NotFound {
                            app.state.home.unsupported = true;
                            if app.state.route == Route::Home {
                                app.navigate(Route::Albums { detail: None }, None, cx);
                            }
                        }
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn render_home_view(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let refresh_btn = (!self.state.connection.offline_mode).then(|| {
            secondary_icon_button(
                "home-refresh",
                Icon::Refresh,
                if self.state.home.load == HomeLoad::Refreshing {
                    "Refreshing..."
                } else {
                    "Refresh"
                },
                false,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| this.action_refresh_home(cx)))
            .into_any_element()
        });
        let header = card_page_header("Radio & Mixes", None, refresh_btn, tokens);
        let visible: Vec<&MixSection> = self
            .state
            .home
            .sections
            .iter()
            .filter(|s| HomeState::is_section_visible(s))
            .collect();

        if visible.is_empty() {
            let msg = if self.state.home.load == HomeLoad::Refreshing {
                "Loading stations and mixes..."
            } else if self.state.home.load == HomeLoad::Failed {
                "Could not load stations and mixes"
            } else {
                "No stations or mixes available yet"
            };
            return div()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(header)
                .child(empty_stage(msg, tokens))
                .into_any_element();
        }

        let mut body = div()
            .w_full()
            .px(px(24.0))
            .pt(px(8.0))
            .pb(px(28.0))
            .flex()
            .flex_col()
            .gap(px(28.0));

        for (s_idx, section) in visible.into_iter().enumerate() {
            body = body.child(self.render_mix_section(s_idx, section, tokens, cx));
        }

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("home-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_mix_section(
        &self,
        s_idx: usize,
        section: &MixSection,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let error_text = section_error_text(section);
        let needs_link = section.is_unlinked();

        let section_header = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child(section.provider_name.clone()),
            )
            .child(render_source_badge(&section.provider_name, tokens));

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_header);

        if let Some(err) = error_text {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_faint)
                            .child(err),
                    )
                    .when(needs_link, |row| {
                        row.child(
                            div()
                                .id(("home-connect", s_idx))
                                .px(px(10.0))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .bg(tokens.control_fill)
                                .border_1()
                                .border_color(tokens.surface_line)
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.ink_primary)
                                .cursor_pointer()
                                .hover(|s| s.bg(tokens.hover_fill))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.navigate(Route::Sources, Some(window), cx);
                                }))
                                .child("Connect"),
                        )
                    }),
            );
        }

        if !section.mixes.is_empty() {
            let mut row_strip = div()
                .id(("home-shelf", s_idx))
                .w_full()
                .overflow_x_scroll()
                .flex()
                .items_start()
                .gap(px(20.0))
                .pb(px(4.0));
            for (m_idx, mix) in section.mixes.iter().enumerate() {
                row_strip = row_strip.child(self.render_mix_card(
                    s_idx * 1000 + m_idx,
                    &section.provider,
                    mix,
                    tokens,
                    cx,
                ));
            }
            col = col.child(row_strip);
        }

        col.into_any_element()
    }
}
