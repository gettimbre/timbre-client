//! Virtualized `uniform_list` Tracks browser inside the content card with
//! `56px` page header, borderless `28px` table header, and `40x40` mini covers.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::state::{TrackSort, format_track_count};
use crate::app::surface::card_page_header;
use crate::app::tracks_row::{TrackRowCtx, render_track_list_row};
use crate::app::widgets::{flex_grow_weight, text_tab};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px, uniform_list,
};
use timbre_client_kernel::FavoriteKind;

impl TimbreApp {
    pub(crate) fn render_tracks_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let total = self.state.tracks.len();
        let count_str = (total > 0).then(|| format_track_count(total));
        let sort_tabs = (total > 0).then(|| self.render_tracks_sort_tabs(&tokens, cx));
        let header = card_page_header("Tracks", count_str, sort_tabs, &tokens);

        let vp_w = f32::from(window.viewport_size().width);
        let sidebar_w = if self.state.sidebar_open { 232.0 } else { 8.0 };
        let drawer_w = if self.state.right_drawer_open {
            308.0
        } else {
            0.0
        };
        let card_w = (vp_w - sidebar_w - drawer_w - 8.0).max(0.0);
        let show_album = card_w >= 900.0;

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(if total == 0 {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("No mirrored songs yet"),
                    )
                    .into_any_element()
            } else {
                self.render_tracks_table(total, show_album, &tokens, cx)
            })
    }

    fn render_tracks_table(
        &self,
        total: usize,
        show_album: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let playback = self.state.playback_state;
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let scroll = self.tracks_scroll.clone();
        let tok = *tokens;
        let view = cx.entity().downgrade();
        let view_list = view.clone();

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
                    .child(
                        uniform_list("all-tracks-list", total, move |range, _, cx| {
                            let Some(app_entity) = view_list.upgrade() else {
                                return Vec::new();
                            };
                            app_entity.update(cx, |app, cx| {
                                let mut rows = Vec::with_capacity(range.len());
                                for idx in range {
                                    let Some(art_id) =
                                        app.state.tracks.get(idx).map(|t| t.cover_art_id.clone())
                                    else {
                                        continue;
                                    };
                                    let art = app.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
                                    let Some(track) = app.state.tracks.get(idx) else {
                                        continue;
                                    };
                                    let is_active = active_id.as_ref() == Some(&track.id);
                                    let is_fav = app.state.favorite_set.contains(&(
                                        FavoriteKind::Track,
                                        track.id.as_str().to_owned(),
                                    ));
                                    rows.push(render_track_list_row(
                                        idx,
                                        track,
                                        art,
                                        TrackRowCtx {
                                            is_active,
                                            playback,
                                            show_album,
                                            is_fav,
                                            theme,
                                        },
                                        &tok,
                                        &view_list,
                                    ));
                                }
                                rows
                            })
                        })
                        .size_full()
                        .track_scroll(scroll),
                    ),
            )
            .into_any_element()
    }

    fn render_tracks_sort_tabs(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex_shrink_0().flex().items_center().gap(px(4.0));
        for sort in TrackSort::ALL {
            row = row.child(
                text_tab(
                    SharedString::from(format!("trk-sort-{}", sort.label())),
                    sort.label(),
                    self.state.track_sort == sort,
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
