//! Dedicated instant local Search view (`Ctrl+K`, `max-w: 1080px`) powered by
//! `core::SearchIndex` with borderless `control_fill` search input and underline tabs.

use crate::app::TimbreApp;
use crate::app::search_results::collect_search_matches;
use crate::app::state::SearchFilter;
use crate::app::surface::card_page_header;
use crate::app::widgets::{borderless_icon_button, secondary_button, text_tab};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{
    AnyElement, AnyView, Context, FontWeight, MouseButton, SharedString, Window, div, hsla,
    prelude::*, px,
};
use std::collections::BTreeSet;
use timbre_client_kernel::ThemeMode;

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

        let page_header = card_page_header("Search", None, None, &tokens);
        let search_box = self.render_search_box(trimmed, window, &tokens, cx);
        let filter_tabs = self.render_search_tabs(&tokens, cx);

        let body = if trimmed.is_empty() && !has_filter {
            self.render_search_idle_card(&tokens)
        } else {
            self.render_search_results(trimmed, &tokens, cx)
        };

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page_header)
            .child(
                div()
                    .id("search-view-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pt(px(4.0))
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
                            .child(filter_tabs)
                            .child(body),
                    ),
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
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_handle.focus(window);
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
                        this.state.search_query.clear();
                        this.search_input
                            .update(cx, |input, cx| input.set_value("", cx));
                        let handle = this.search_input.read(cx).focus_handle().clone();
                        handle.focus(window);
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

    fn render_search_idle_card(&self, tokens: &ThemeTokens) -> AnyElement {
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
                    .child(
                        AnyView::from(self.search_empty_sphere.clone())
                            .cached(cached_fixed(40.0, 40.0)),
                    ),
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
            .gap(px(14.0));
        for (idx, (label, target)) in filters.into_iter().enumerate() {
            let active = self.state.search_filter == target;
            row = row.child(
                text_tab(
                    SharedString::from(format!("srch-pill-{idx}")),
                    label,
                    active,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.search_filter = target.clone();
                    cx.notify();
                })),
            );
        }
        row.into_any_element()
    }

    fn render_search_no_match(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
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
                    .child(
                        AnyView::from(self.search_empty_sphere.clone())
                            .cached(cached_fixed(40.0, 40.0)),
                    ),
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
            .gap(px(24.0))
            .when(top_card.is_some() || !hits.is_empty(), |col| {
                col.child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(24.0))
                        .when_some(top_card, |row, card| {
                            row.child(
                                div()
                                    .w(px(310.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(search_section_heading("Top result", tokens))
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
                                    .gap(px(10.0))
                                    .child(search_section_heading("Tracks", tokens))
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
                        .child(search_section_heading("Albums", tokens))
                        .child(album_cards),
                )
            })
            .into_any_element()
    }
}

fn search_section_heading(label: &'static str, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .text_size(px(17.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_primary)
        .child(label)
}
