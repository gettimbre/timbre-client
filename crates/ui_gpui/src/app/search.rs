//! Dedicated instant local Search view (`Ctrl+K`, `max-w: 1080px`) powered by
//! `core::SearchIndex` with embedded `search_sphere` input and frosted filter chips.

use crate::app::TimbreApp;
use crate::app::search_results::collect_search_matches;
use crate::app::state::SearchFilter;
use crate::app::widgets::{borderless_icon_button, secondary_button};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{
    AnyElement, AnyView, Context, FontWeight, MouseButton, SharedString, Window, div, prelude::*,
    px,
};
use std::collections::BTreeSet;

impl TimbreApp {
    pub(crate) fn render_search_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let query = self.state.search_query.clone();
        let trimmed = query.trim();
        let has_filter = self.state.search_filter != SearchFilter::All;

        let search_box = self.render_search_box(trimmed, window, &tokens, cx);
        let filter_pills = self.render_search_pills(&tokens, cx);

        let body = if trimmed.is_empty() && !has_filter {
            self.render_search_idle_card(&tokens)
        } else {
            self.render_search_results(trimmed, &tokens, cx)
        };

        div()
            .id("search-view-scroll")
            .size_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .px(px(28.0))
            .pt(px(6.0))
            .pb(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(search_box)
                    .child(filter_pills)
                    .child(body),
            )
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

        div()
            .id("search-input-box")
            .w_full()
            .h(px(48.0))
            .px(px(16.0))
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
            .gap(px(12.0))
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_handle.focus(window);
            })
            .child(
                div()
                    .w(px(22.0))
                    .h(px(22.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        AnyView::from(self.search_bar_sphere.clone())
                            .cached(cached_fixed(22.0, 22.0)),
                    ),
            )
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
                        this.state.search_query.clear();
                        this.search_input
                            .update(cx, |input, cx| input.set_value("", cx));
                        let handle = this.search_input.read(cx).focus_handle().clone();
                        handle.focus(window);
                        this.sync_leaf_views(cx);
                        cx.notify();
                    })),
                )
            })
            .into_any_element()
    }

    fn render_search_idle_card(&self, tokens: &ThemeTokens) -> AnyElement {
        div()
            .p(px(36.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(44.0))
                    .h(px(44.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        AnyView::from(self.search_empty_sphere.clone())
                            .cached(cached_fixed(44.0, 44.0)),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child("Search your library instantly"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child("Match albums, artists, tracks, or select a filter chip above"),
            )
            .into_any_element()
    }

    fn render_search_pills(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let genres: Vec<String> = self
            .state
            .albums
            .iter()
            .flat_map(|al| al.genres.iter())
            .filter(|g| !g.trim().is_empty())
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(5)
            .collect();

        let mut filters = vec![
            ("All".to_owned(), SearchFilter::All),
            ("Albums".to_owned(), SearchFilter::Albums),
            ("Tracks".to_owned(), SearchFilter::Tracks),
        ];
        for g in genres {
            filters.push((g.clone(), SearchFilter::Genre(g)));
        }

        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for (idx, (label, target)) in filters.into_iter().enumerate() {
            let active = self.state.search_filter == target;
            row = row.child(if active {
                div()
                    .id(SharedString::from(format!("srch-pill-{idx}")))
                    .h(px(30.0))
                    .px(px(14.0))
                    .rounded(px(9.0))
                    .bg(tokens.cta_background())
                    .hover(|s| s.opacity(0.92))
                    .flex()
                    .items_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.search_filter = target.clone();
                        cx.notify();
                    }))
                    .child(label)
            } else {
                div()
                    .id(SharedString::from(format!("srch-pill-{idx}")))
                    .h(px(30.0))
                    .px(px(14.0))
                    .rounded(px(9.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_card)
                    .hover(|s| s.bg(tokens.hover_fill).border_color(tokens.line_hi))
                    .flex()
                    .items_center()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.search_filter = target.clone();
                        cx.notify();
                    }))
                    .child(label)
            });
        }
        row.into_any_element()
    }

    fn render_search_no_match(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .p(px(32.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(44.0))
                    .h(px(44.0))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        AnyView::from(self.search_empty_sphere.clone())
                            .cached(cached_fixed(44.0, 44.0)),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child("Nothing matched your search"),
            )
            .child(
                secondary_button("search-clear-btn", "Reset search", false, tokens).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.state.search_query.clear();
                        this.state.search_filter = SearchFilter::All;
                        this.search_input
                            .update(cx, |input, cx| input.set_value("", cx));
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
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (hits, matching_albums) = collect_search_matches(&self.state, trimmed);
        if hits.is_empty() && matching_albums.is_empty() {
            return self.render_search_no_match(tokens, cx);
        }

        let top_card = if let Some(al) = matching_albums.first() {
            Some(self.render_search_top_album(al, tokens, cx))
        } else {
            hits.first()
                .map(|top| self.render_search_top_track(top, tokens, cx))
        };
        let album_cards = self.render_search_albums(&matching_albums, tokens, cx);
        let track_rows = self.render_search_tracks(&hits, tokens, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .when(top_card.is_some() || !hits.is_empty(), |col| {
                col.child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(22.0))
                        .when_some(top_card, |row, card| {
                            row.child(
                                div()
                                    .w(px(310.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(section_kicker("TOP RESULT", tokens))
                                    .child(card),
                            )
                        })
                        .when(!hits.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(section_kicker("TRACKS", tokens))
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
                        .gap(px(8.0))
                        .child(section_kicker("ALBUMS", tokens))
                        .child(album_cards),
                )
            })
            .into_any_element()
    }
}

fn section_kicker(label: &'static str, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_faint)
        .child(label)
}
