//! Single-stage `Albums` workspace inside the content card switching between
//! the Cover Gallery (with inline `text_tab` filter/sort) and `Album Detail`.

use crate::app::TimbreApp;
use crate::app::layout::content_card_width;
use crate::app::state::{AlbumFilter, format_album_count, format_count};
use crate::app::surface::card_page_header_tall;
use crate::app::widgets::{empty_stage, text_tab};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, ScrollStrategy, Window, div, prelude::*};
use timbre_client_kernel::AlbumSort;

const ALBUM_SORTS: [(AlbumSort, &str); 4] = [
    (AlbumSort::Newest, "Recently added"),
    (AlbumSort::Name, "A-Z"),
    (AlbumSort::Artist, "Artist"),
    (AlbumSort::Year, "Year"),
];

impl TimbreApp {
    pub(crate) fn render_albums_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total = self.state.catalog.unified.albums.len();
        let filtered = self.state.catalog.unified.filtered_album_indices.len();
        let count_str = (total > 0).then(|| {
            if filtered == total {
                format_album_count(total)
            } else {
                format!(
                    "{} of {}",
                    format_count(filtered),
                    format_album_count(total)
                )
            }
        });
        let card_w = content_card_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let right_controls =
            (total > 0).then(|| self.render_albums_header_tabs(card_w < 640.0, tokens, cx));
        let header = card_page_header_tall("Albums", count_str, right_controls, 64.0, tokens);
        let chips = self.render_source_filter_bar("al-src", tokens, cx);

        if total == 0 {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .children(chips)
                .child(self.render_no_source_empty("No albums in catalog yet", tokens, cx))
                .into_any_element();
        }

        let filtered_empty = self.state.catalog.unified.filtered_album_indices.is_empty();

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(chips)
            .child(if filtered_empty {
                empty_stage("No albums match this filter", tokens)
            } else {
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_unified_album_grid(window, tokens, cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_albums_header_tabs(
        &self,
        compact: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab_gap = if compact { 2.0 } else { 4.0 };
        let group_gap = if compact { 8.0 } else { 16.0 };
        let mut filter_group = div().flex().items_center().gap(px(tab_gap));
        for (idx, filter) in AlbumFilter::ALL.into_iter().enumerate() {
            filter_group = filter_group.child(
                text_tab(
                    ("al-filter", idx),
                    filter.label(),
                    self.state.catalog.album_filter == filter,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.catalog.set_album_filter(filter);
                    this.album_grid_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                })),
            );
        }

        let mut sort_group = div().flex().items_center().gap(px(tab_gap));
        for (idx, (sort, label)) in ALBUM_SORTS.into_iter().enumerate() {
            sort_group = sort_group.child(
                text_tab(
                    ("al-sort", idx),
                    label,
                    self.state.catalog.album_sort == sort,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_album_sort(sort, cx);
                })),
            );
        }

        div()
            .flex_shrink_1()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(group_gap))
            .child(filter_group)
            .when(!compact, |row| {
                row.child(div().w(px(1.0)).h(px(14.0)).bg(tokens.surface_line))
            })
            .child(sort_group)
            .into_any_element()
    }
}
