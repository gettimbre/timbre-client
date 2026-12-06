//! Single-stage `Albums` workspace inside the content card switching between
//! the Cover Gallery (with inline `text_tab` filter/sort) and `Album Detail`.

use crate::app::TimbreApp;
use crate::app::state::{AlbumFilter, format_count};
use crate::app::surface::card_page_header_tall;
use crate::app::widgets::text_tab;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use timbre_client_kernel::{Album, AlbumSort};

const ALBUM_SORTS: [(AlbumSort, &str); 4] = [
    (AlbumSort::Newest, "Newest"),
    (AlbumSort::Name, "A-Z"),
    (AlbumSort::Artist, "Artist"),
    (AlbumSort::Year, "Year"),
];

impl TimbreApp {
    pub(crate) fn render_albums_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        if self.state.album_detail_open {
            return self.render_album_detail_stage(cx);
        }

        let count_str =
            (!self.state.albums.is_empty()).then(|| format_count(self.state.albums.len()));
        let right_controls =
            (!self.state.albums.is_empty()).then(|| self.render_albums_header_tabs(&tokens, cx));
        let header = card_page_header_tall("Albums", count_str, right_controls, 64.0, &tokens);

        if self.state.albums.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(
                    div().flex_1().flex().items_center().justify_center().child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("No albums in catalog yet"),
                    ),
                )
                .into_any_element();
        }

        let filtered = filtered_albums(&self.state.albums, self.state.album_filter);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(if filtered.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("No albums match this filter"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_album_grid(&filtered, window, cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_albums_header_tabs(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut filter_group = div().flex().items_center().gap(px(4.0));
        for filter in AlbumFilter::ALL {
            filter_group = filter_group.child(
                text_tab(
                    SharedString::from(format!("al-filter-{}", filter.label())),
                    filter.label(),
                    self.state.album_filter == filter,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.album_filter = filter;
                    cx.notify();
                })),
            );
        }

        let mut sort_group = div().flex().items_center().gap(px(4.0));
        for (sort, label) in ALBUM_SORTS {
            sort_group = sort_group.child(
                text_tab(
                    SharedString::from(format!("al-sort-{label}")),
                    label,
                    self.state.album_sort == sort,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_album_sort(sort, cx);
                })),
            );
        }

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(16.0))
            .child(filter_group)
            .child(div().w(px(1.0)).h(px(14.0)).bg(tokens.surface_line))
            .child(sort_group)
            .into_any_element()
    }
}

fn filtered_albums(albums: &[Album], filter: AlbumFilter) -> Vec<Album> {
    match filter {
        AlbumFilter::All => albums.to_vec(),
        AlbumFilter::Artwork => albums
            .iter()
            .filter(|a| a.cover_art_id.is_some())
            .cloned()
            .collect(),
        AlbumFilter::Coverless => albums
            .iter()
            .filter(|a| a.cover_art_id.is_none())
            .cloned()
            .collect(),
    }
}
