//! Dedicated instant local Search view (`Ctrl+K`, `max-w: 1060px`) powered by
//! `core::SearchIndex` (`<16ms`, Cyrillic `yo -> ye` and NFD diacritic folding).

use crate::app::TimbreApp;
use crate::app::state::NavSection;
use crate::app::widgets::{primary_button, render_cover_box, secondary_button};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fixed;
use gpui::{AnyElement, AnyView, Context, SharedString, div, prelude::*, px};
use timbre_client_core::fold_text;
use timbre_client_kernel::{Album, SearchEntry};

impl TimbreApp {
    pub(crate) fn render_search_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let query = self.state.search_query.clone();
        let trimmed = query.trim();

        let body = if trimmed.is_empty() {
            div()
                .p(px(28.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .child(AnyView::from(self.search_sphere.clone()).cached(cached_fixed(48.0, 48.0)))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .child("Type to search your library instantly"),
                )
                .into_any_element()
        } else {
            self.render_search_results(trimmed, tokens, cx)
        };

        div()
            .id("search-view-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1060.0))
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(self.search_input.clone())
                    .child(body),
            )
    }

    fn render_search_results(
        &mut self,
        trimmed: &str,
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hits: Vec<SearchEntry> = self
            .state
            .search_index
            .search(trimmed, 30)
            .into_iter()
            .map(|h| h.entry.clone())
            .collect();
        let folded_q = fold_text(trimmed);
        let matching_albums: Vec<Album> = self
            .state
            .albums
            .iter()
            .filter(|al| {
                fold_text(&al.name).contains(&folded_q)
                    || fold_text(&al.display_artist).contains(&folded_q)
            })
            .take(6)
            .cloned()
            .collect();

        if hits.is_empty() && matching_albums.is_empty() {
            return div()
                .p(px(32.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .child(AnyView::from(self.search_sphere.clone()).cached(cached_fixed(48.0, 48.0)))
                .child(
                    div()
                        .text_sm()
                        .text_color(tokens.ink_primary)
                        .child("Nothing matched your search"),
                )
                .child(
                    secondary_button("search-clear-btn", "Clear search", false, tokens).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.state.search_query.clear();
                            this.search_input
                                .update(cx, |input, cx| input.set_value("", cx));
                            this.sync_leaf_views(cx);
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element();
        }

        let top_card = hits
            .first()
            .map(|top| render_search_top_card(top, tokens, cx));
        let album_cards = self.render_search_albums(&matching_albums, tokens, cx);
        let track_rows = render_search_tracks(&hits, tokens, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .when_some(top_card, gpui::ParentElement::child)
            .when(!matching_albums.is_empty(), |col| {
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().text_xs().text_color(tokens.ink_faint).child("Albums"))
                        .child(album_cards),
                )
            })
            .when(!hits.is_empty(), |col| {
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().text_xs().text_color(tokens.ink_faint).child("Tracks"))
                        .child(track_rows),
                )
            })
            .into_any_element()
    }

    fn render_search_albums(
        &mut self,
        albums: &[Album],
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut album_cards = div().flex().flex_wrap().gap(px(12.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), false, cx);
            let aid = al.id.clone();
            album_cards = album_cards.child(
                div()
                    .id(SharedString::from(format!("srch-al-{idx}")))
                    .w(px(146.0))
                    .p(px(6.0))
                    .rounded(px(6.0))
                    .hover(|s| s.bg(tokens.hover_fill))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.nav = NavSection::Albums;
                        this.state.grid_showing_detail = true;
                        this.action_select_album(aid.clone(), cx);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        art,
                        al.id.as_str(),
                        134.0,
                        2.0,
                        false,
                        tokens,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .truncate()
                            .child(al.name.clone()),
                    ),
            );
        }
        album_cards.into_any_element()
    }
}

fn render_search_top_card(
    top: &SearchEntry,
    tokens: ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tid = top.id.clone();
    div()
        .p(px(16.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(tokens.line_hi)
        .bg(tokens.pane_card)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Top result"),
                )
                .child(
                    div()
                        .text_base()
                        .text_color(tokens.ink_primary)
                        .truncate()
                        .child(top.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .truncate()
                        .child(format!("{} - {}", top.artist, top.album)),
                ),
        )
        .child(
            primary_button("srch-top-play", "Play", tokens).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.action_play_track_id(tid.clone(), cx);
                },
            )),
        )
        .into_any_element()
}

fn render_search_tracks(
    hits: &[SearchEntry],
    tokens: ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut track_rows = div().flex().flex_col().gap(px(3.0));
    for (idx, hit) in hits.iter().enumerate() {
        let tid = hit.id.clone();
        track_rows = track_rows.child(
            div()
                .id(SharedString::from(format!("srch-tr-{idx}")))
                .h(px(38.0))
                .px(px(12.0))
                .rounded(px(6.0))
                .hover(|s| s.bg(tokens.hover_fill))
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_play_track_id(tid.clone(), cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_xs()
                        .text_color(tokens.ink_primary)
                        .truncate()
                        .child(hit.title.clone()),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .truncate()
                        .child(hit.artist.clone()),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .truncate()
                        .child(hit.album.clone()),
                ),
        );
    }
    track_rows.into_any_element()
}
