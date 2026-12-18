//! Dedicated instant local and unified federated Search view (`Ctrl+K`, `max-w: 1080px`).

#[path = "search_unified.rs"]
mod unified;
#[path = "search_unified_row.rs"]
mod unified_row;

use crate::app::TimbreApp;
use crate::app::layout::content_card_inner_width;
use crate::app::motion::motion_wrap_flow;
use crate::app::search_results::ensure_cached_search;
use crate::app::state::{SearchFilter, SearchScope};
use crate::app::surface::{SCROLL_END_PAD_PX, card_page_header};
use crate::app::widgets::{borderless_icon_button, secondary_button, section_heading, text_tab};
use crate::brand_mark::brand_mark;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Background, Context, FontWeight, MouseButton, Window, div, hsla, point, prelude::*,
};
use std::time::Instant;
use timbre_client_kernel::ThemeMode;

impl TimbreApp {
    pub(crate) fn render_search_view(
        &mut self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let trimmed = self.state.search_query.trim().to_owned();
        let has_filter = self.state.search_filter != SearchFilter::All;

        let page_header = card_page_header("Search", None, None, tokens);
        let search_box = self.render_search_box(&trimmed, window, tokens, cx);
        let search_row = self.render_search_row(search_box, window, tokens, cx);
        let unified_active = self.state.sources.search_scope == SearchScope::All
            && !self.state.connection.offline_mode
            && self.state.sources.has_searchable_providers();
        let remote_provider = match &self.state.sources.search_scope {
            SearchScope::Provider(pid) => Some(pid.clone()),
            SearchScope::All | SearchScope::Library => None,
        };
        let show_local_tabs = self.state.sources.search_scope == SearchScope::Library
            || (self.state.sources.search_scope == SearchScope::All && !unified_active);
        let filter_tabs = show_local_tabs.then(|| self.render_search_tabs(tokens, cx));

        let raw_body = if let Some(pid) = remote_provider.as_deref() {
            self.render_remote_search_body(pid, &trimmed, tokens, cx)
        } else if unified_active && !trimmed.is_empty() {
            self.render_unified_search_body(&trimmed, window, tokens, cx)
        } else if trimmed.is_empty() && !has_filter {
            self.render_search_suggested(tokens, cx)
        } else {
            self.render_search_results(&trimmed, window, tokens, cx)
        };
        let sample = self.state.search_motion.sample(Instant::now());
        let veil_bg: Background = sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );
        let body = motion_wrap_flow(raw_body, sample, veil_bg, 8.0);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page_header)
            .child(smooth_scroll_div(
                &self.search_scroll,
                &self.smooth_scrolls.search,
                self.state.reduce_motion,
                div()
                    .id("search-view-scroll")
                    .track_scroll(&self.search_scroll)
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pt(px(4.0))
                    .pb(px(SCROLL_END_PAD_PX))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(search_row)
                            .when_some(filter_tabs, gpui::ParentElement::child)
                            .child(body),
                    ),
            ))
    }

    fn render_search_box(
        &self,
        trimmed: &str,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.search_input.read(cx).is_focused(window);
        let focus_handle = self.search_input.read(cx).focus_handle().clone();
        let is_light = self.state.theme == ThemeMode::Light;
        let fill_bg = if focused {
            if is_light {
                hsla(0.0, 0.0, 0.0, 0.06)
            } else {
                hsla(0.0, 0.0, 1.0, 0.08)
            }
        } else {
            tokens.control_fill
        };

        let mut box_el = div()
            .id("search-input-box")
            .w_full()
            .h(px(44.0))
            .px(px(14.0))
            .rounded(px(10.0))
            .bg(fill_bg)
            .flex()
            .items_center()
            .gap(px(12.0))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_handle.focus(window, cx);
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(icon(Icon::Search, 16.0, tokens.ink_faint))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.search_input.clone()),
            )
            .when(!trimmed.is_empty(), |row| {
                row.child(
                    borderless_icon_button(
                        "search-clear-x",
                        Icon::Close,
                        14.0,
                        26.0,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        let was_non_empty = !this.state.search_query.trim().is_empty();
                        this.state.search_query.clear();
                        this.state.catalog.cached_search = None;
                        this.state.sources.clear_remote_search();
                        this.search_input
                            .update(cx, |input, cx| input.set_value("", cx));
                        if was_non_empty {
                            this.trigger_search_motion();
                        }
                        let handle = this.search_input.read(cx).focus_handle().clone();
                        handle.focus(window, cx);
                        this.sync_leaf_views(cx);
                        cx.notify();
                    })),
                )
            });

        if focused {
            let focus_ring = if is_light {
                hsla(0.0, 0.0, 0.0, 0.14)
            } else {
                hsla(0.0, 0.0, 1.0, 0.16)
            };
            box_el = box_el.border_1().border_color(focus_ring);
        }

        box_el.into_any_element()
    }

    pub(crate) fn render_search_idle_card(tokens: &ThemeTokens) -> AnyElement {
        div()
            .w_full()
            .pt(px(136.0))
            .pb(px(40.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(40.0))
                    .h(px(40.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(brand_mark(40.0, tokens)),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child("Search your library instantly"),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(tokens.ink_secondary)
                    .child("Match albums, artists, songs, or select a filter above"),
            )
            .into_any_element()
    }

    fn render_search_tabs(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut filters = vec![
            ("All".to_owned(), SearchFilter::All),
            ("Albums".to_owned(), SearchFilter::Albums),
            ("Tracks".to_owned(), SearchFilter::Tracks),
        ];
        for g in self.state.catalog.genres.iter().take(8) {
            filters.push((g.clone(), SearchFilter::Genre(g.clone())));
        }

        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.0));
        for (idx, (label, target)) in filters.into_iter().enumerate() {
            let active = self.state.search_filter == target;
            row = row.child(
                text_tab(("srch-pill", idx), label, active, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if this.state.search_filter != target {
                            this.state.search_filter = target.clone();
                            this.state.catalog.cached_search = None;
                            this.search_scroll.set_offset(point(px(0.0), px(0.0)));
                            this.trigger_search_motion();
                            cx.notify();
                        }
                    },
                )),
            );
        }
        row.into_any_element()
    }

    fn render_search_no_match(tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .pt(px(124.0))
            .pb(px(40.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(40.0))
                    .h(px(40.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(brand_mark(40.0, tokens)),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child("Nothing matched your search"),
            )
            .child(
                secondary_button("search-clear-btn", "Reset search", false, tokens).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.state.search_query.clear();
                        this.state.search_filter = SearchFilter::All;
                        this.state.catalog.cached_search = None;
                        this.search_input
                            .update(cx, |input, cx| input.set_value("", cx));
                        this.trigger_search_motion();
                        this.sync_leaf_views(cx);
                        cx.notify();
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_search_results(
        &mut self,
        trimmed: &str,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ensure_cached_search(&mut self.state, trimmed);
        let Some(cached) = self.state.catalog.cached_search.as_ref() else {
            return Self::render_search_no_match(tokens, cx);
        };
        let hits = &cached.hits;
        let matching_albums = &cached.albums;
        if hits.is_empty() && matching_albums.is_empty() {
            return Self::render_search_no_match(tokens, cx);
        }

        let tracks_only = self.state.search_filter == SearchFilter::Tracks;
        let top_card = if tracks_only {
            None
        } else if let Some(al) = matching_albums.first() {
            Some(self.render_search_top_album(al, tokens, cx))
        } else {
            hits.first()
                .map(|top| self.render_search_top_track(top, tokens, cx))
        };
        let inner_w = content_card_inner_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let album_cards = self.render_search_albums(matching_albums, inner_w, tokens, cx);
        let track_limit = if tracks_only { hits.len() } else { 5 };
        let track_rows = self.render_search_tracks(hits, track_limit, tokens, cx);
        let stack_top = inner_w < 680.0;
        let top_card_w = (inner_w * 0.28).clamp(290.0, 420.0).floor();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .when(top_card.is_some() || !hits.is_empty(), |col| {
                col.child(
                    div()
                        .w_full()
                        .flex()
                        .when(stack_top, gpui::Styled::flex_col)
                        .when(!stack_top, gpui::Styled::items_start)
                        .gap(px(24.0))
                        .when_some(top_card, |row, card| {
                            row.child(
                                div()
                                    .when(stack_top, gpui::Styled::w_full)
                                    .when(!stack_top, |d| d.w(px(top_card_w)).flex_shrink_0())
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(section_heading("Top result", tokens))
                                    .child(card),
                            )
                        })
                        .when(!hits.is_empty(), |row| {
                            row.child(
                                div()
                                    .when(stack_top, gpui::Styled::w_full)
                                    .when(!stack_top, |d| d.flex_1().min_w(px(0.0)))
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(section_heading("Tracks", tokens))
                                    .child(track_rows),
                            )
                        }),
                )
            })
            .when(!matching_albums.is_empty(), |col| {
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(section_heading("Albums", tokens))
                        .child(album_cards),
                )
            })
            .into_any_element()
    }
}
