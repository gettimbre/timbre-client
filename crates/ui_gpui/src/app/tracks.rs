//! Virtualized `uniform_list` Tracks browser inside the content card with
//! `56px` page header, borderless `28px` table header, and `40x40` mini covers.

use crate::app::TimbreApp;
use crate::app::layout::content_card_width;
use crate::app::state::{TrackSort, format_track_count};
use crate::app::surface::card_page_header;
use crate::app::widgets::{empty_stage, flex_grow_weight, text_tab};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*};

impl TimbreApp {
    pub(crate) fn render_tracks_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let all_total = self.state.catalog.unified.tracks.len();
        let total = self.state.catalog.unified.filtered_track_indices.len();
        let count_str = (all_total > 0).then(|| format_track_count(total));
        let sort_tabs = (all_total > 0).then(|| self.render_tracks_sort_tabs(tokens, cx));
        let header = card_page_header("Tracks", count_str, sort_tabs, tokens);
        let chips = self.render_source_filter_bar("trk-src", tokens, cx);

        let card_w = content_card_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let show_album = card_w >= 760.0;

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(chips)
            .child(if all_total == 0 {
                self.render_no_source_empty("No tracks in library yet", tokens, cx)
            } else if total == 0 {
                empty_stage("No tracks match this filter", tokens)
            } else {
                self.render_tracks_table(total, show_album, tokens, cx)
            })
    }

    fn render_tracks_table(
        &self,
        total: usize,
        show_album: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = self.render_unified_tracks_list(total, show_album, tokens, cx);

        div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .px(px(24.0))
            .pb(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(render_tracks_table_header(show_album, tokens))
            .child(div().h(px(2.0)))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_tracks_sort_tabs(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex_shrink_0().flex().items_center().gap(px(4.0));
        for (idx, sort) in TrackSort::ALL.into_iter().enumerate() {
            row = row.child(
                text_tab(
                    ("trk-sort", idx),
                    sort.label(),
                    self.state.catalog.track_sort == sort,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_track_sort(sort, cx);
                })),
            );
        }
        row.into_any_element()
    }
}

fn render_tracks_table_header(show_album: bool, tokens: &ThemeTokens) -> AnyElement {
    let title_col = flex_grow_weight(div().min_w(px(0.0)), 1.6)
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_faint)
        .child("Title");

    div()
        .w_full()
        .h(px(28.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(div().w(px(40.0)).flex_shrink_0())
        .child(title_col)
        .when(show_album, |row| {
            row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_faint)
                    .child("Album"),
            )
        })
        .child(div().w(px(64.0)).flex_shrink_0())
        .child(
            div()
                .w(px(52.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .child(icon(Icon::Clock, 13.0, tokens.ink_faint)),
        )
        .into_any_element()
}
