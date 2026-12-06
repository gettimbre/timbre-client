//! Spacious single-stage `Albums` workspace switching smoothly between the
//! responsive Cover Gallery (`c-library`) and wide cinematic `Album Detail`
//! (`c-detail` / `c-aura` / `c-light`).

use crate::app::TimbreApp;
use crate::app::state::AlbumFilter;
use crate::app::widgets::segment_button;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use timbre_client_kernel::{Album, AlbumSort};

const ALBUM_SORTS: [(AlbumSort, &str); 4] = [
    (AlbumSort::Name, "A-Z"),
    (AlbumSort::Newest, "Newest"),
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

        if self.state.albums.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("No albums in catalog yet"),
                )
                .into_any_element();
        }

        let filtered = filtered_albums(&self.state.albums, self.state.album_filter);
        let controls = self.render_albums_filter_bar(&tokens, cx);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(controls)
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

    fn render_albums_filter_bar(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut filter_group = div()
            .p(px(3.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .gap(px(2.0));

        for filter in AlbumFilter::ALL {
            filter_group = filter_group.child(
                segment_button(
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

        let mut sort_group = div()
            .p(px(3.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .gap(px(2.0));

        for (sort, label) in ALBUM_SORTS {
            sort_group = sort_group.child(
                segment_button(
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
            .w_full()
            .px(px(28.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(filter_group)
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
