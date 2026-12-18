//! Virtualized `uniform_list` Tracks browser inside the content card with
//! `56px` page header, borderless `28px` table header, and `40x40` mini covers.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::layout::content_card_width;
use crate::app::state::{TrackSort, format_track_count};
use crate::app::surface::{SCROLL_END_PAD_PX, card_page_header};
use crate::app::tracks_row::{RemoteBadges, TrackRowCtx, render_track_list_row};
use crate::app::widgets::{empty_stage, flex_grow_weight, text_tab};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, uniform_list};
use timbre_client_kernel::PlaybackState;

impl TimbreApp {
    pub(crate) fn render_tracks_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total = self.state.catalog.active_track_order().len();
        let count_str = (total > 0).then(|| format_track_count(total));
        let sort_tabs = (total > 0).then(|| self.render_tracks_sort_tabs(tokens, cx));
        let header = card_page_header("Tracks", count_str, sort_tabs, tokens);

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
            .child(if total == 0 {
                empty_stage("No mirrored songs yet", tokens)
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
        let theme = self.state.theme;
        let playback = self.state.playback.playback_state;
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let tok = *tokens;
        let view_list = cx.entity().downgrade();

        let list = uniform_list("all-tracks-list", total, move |range, _, cx| {
            let Some(app_entity) = view_list.upgrade() else {
                return Vec::new();
            };
            app_entity.update(cx, |app, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for idx in range {
                    let Some(track) = app.state.catalog.sorted_track_at(idx) else {
                        continue;
                    };
                    let art = app.cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
                    let is_active = active_id.as_ref() == Some(&track.id);
                    let active_loaded = is_active
                        && (app.state.playback.engine_has_track
                            || playback != PlaybackState::Stopped);
                    let is_fav = app.state.catalog.is_track_favorite(&track.id);
                    let badges = RemoteBadges {
                        provider: app.state.sources.provider_badge_label(&track.id),
                        unavailability: app
                            .state
                            .track_row_unavailability(&track.id, active_loaded),
                        is_preview: app.state.sources.is_preview_only(&track.id),
                    };
                    rows.push(render_track_list_row(
                        idx,
                        track,
                        art,
                        &TrackRowCtx {
                            is_active,
                            playback,
                            show_album,
                            is_fav,
                            theme,
                            badges,
                        },
                        &tok,
                        &view_list,
                    ));
                }
                rows
            })
        })
        .size_full()
        .pb(px(SCROLL_END_PAD_PX))
        .track_scroll(&self.tracks_scroll);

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
                    .child(smooth_scroll_list(
                        &self.tracks_scroll,
                        &self.smooth_scrolls.tracks,
                        self.state.reduce_motion,
                        list,
                    )),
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
