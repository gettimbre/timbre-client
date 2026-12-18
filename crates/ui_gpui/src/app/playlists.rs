//! Borderless `260px` Playlists list with inline create input + solid `+` button,
//! paired with transparent hydrated playlist detail inside the content card.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::album_tracks::{SecondaryRowIds, render_secondary_track_row};
use crate::app::ellipsis::EllipsisExt;
use crate::app::layout::{content_card_width, split_list_width};
use crate::app::playlists_header::{render_playlist_detail_header, render_playlist_list_row};
use crate::app::state::unified::CatalogRow;
use crate::app::state::{LoadPhase, format_album_runtime, format_count, format_track_count};
use crate::app::surface::card_page_header;
use crate::app::unified_views::{remote_badge_for, render_remote_playlist_list_row};
use crate::app::widgets::empty_stage;
use crate::icons::Icon;
use crate::scale::px;
use crate::smooth_scroll::{smooth_scroll_div, smooth_scroll_list};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, uniform_list};
use std::time::Instant;
use timbre_client_kernel::Playlist;

const PL_ROW_IDS: SecondaryRowIds = SecondaryRowIds {
    row: "pl-tr",
    fav: "pl-tr-fav",
    queue: "pl-tr-q",
};

impl TimbreApp {
    pub(crate) fn render_playlists_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let all_total = self.state.catalog.unified.playlists.len();
        let total = self.state.catalog.unified.filtered_playlist_indices.len();
        let count_str = (all_total > 0).then(|| format_count(total));
        let page_header = card_page_header("Playlists", count_str, None, tokens);
        let chips = self.render_source_filter_bar("pl-src", tokens, cx);

        let card_w = content_card_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let split_w = split_list_width(card_w);
        let left_col = self.render_playlist_sidebar(split_w, tokens, cx);
        let detail = if let Some((playlist, tracks)) = self.state.selected_playlist.value() {
            self.render_playlist_detail(playlist, tracks.len(), tokens, cx)
        } else {
            self.render_playlist_pending_stage(tokens)
        };

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page_header)
            .children(chips)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .child(left_col)
                    .child(detail),
            )
    }

    fn render_playlist_sidebar(
        &self,
        split_w: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_id = self.state.selected_playlist.id();
        let view = cx.entity().downgrade();
        let mut list = div().flex().flex_col().gap(px(2.0));
        for &raw_idx in self.state.catalog.unified.filtered_playlist_indices.iter() {
            let Some(i) = usize::try_from(raw_idx).ok() else {
                continue;
            };
            let Some(entry) = self.state.catalog.unified.playlists.get(i) else {
                continue;
            };
            match entry {
                CatalogRow::Local(pl) => {
                    list = list.child(render_playlist_list_row(i, pl, selected_id, tokens, cx));
                }
                CatalogRow::Remote(item) => {
                    let badge = remote_badge_for(self, item);
                    list = list.child(render_remote_playlist_list_row(
                        i, item, &badge, tokens, &view,
                    ));
                }
            }
        }

        div()
            .w(px(split_w))
            .h_full()
            .flex_shrink_0()
            .pl(px(12.0))
            .pr(px(8.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(!self.state.connection.offline_mode, |col| {
                col.child(self.render_playlist_create_row(tokens, cx))
            })
            .child(smooth_scroll_div(
                &self.playlists_list_scroll,
                &self.smooth_scrolls.playlists_list,
                self.state.reduce_motion,
                div()
                    .id("pl-list-scroll")
                    .track_scroll(&self.playlists_list_scroll)
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(list),
            ))
            .into_any_element()
    }

    fn render_playlist_create_row(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px(px(12.0))
            .pt(px(2.0))
            .pb(px(10.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.new_playlist_input.clone()),
            )
            .child(
                div()
                    .id("pl-create-btn")
                    .w(px(36.0))
                    .h(px(36.0))
                    .flex_shrink_0()
                    .rounded(px(8.0))
                    .bg(tokens.accent)
                    .hover(|s| s.opacity(0.90))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_create_playlist(cx)))
                    .child(crate::icons::icon(Icon::Plus, 15.0, tokens.on_accent)),
            )
            .into_any_element()
    }

    fn render_playlist_pending_stage(&self, tokens: &ThemeTokens) -> AnyElement {
        let phase = self.state.selected_playlist.phase(Instant::now());
        if let Some(pid) = self.state.selected_playlist.id()
            && let Some(summary) = self.state.catalog.playlists.iter().find(|p| &p.id == pid)
        {
            let count = usize::try_from(summary.song_count).unwrap_or(0);
            let sub = format!(
                "{}  \u{00b7}  {}",
                format_track_count(count),
                format_album_runtime(summary.duration_ms)
            );
            return div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(24.0))
                .pt(px(4.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_secondary)
                                .child("Playlist"),
                        )
                        .child(
                            div()
                                .text_size(px(28.0))
                                .line_height(px(32.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_primary)
                                .child_ellipsis(summary.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(tokens.ink_faint)
                                .child(sub),
                        ),
                )
                .when(phase == LoadPhase::Slow, |col| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("Loading tracks..."),
                    )
                })
                .into_any_element();
        }
        match phase {
            LoadPhase::Grace => div().flex_1().min_w(px(0.0)).h_full().into_any_element(),
            LoadPhase::Slow => empty_stage("Loading playlist...", tokens),
            LoadPhase::Empty | LoadPhase::Ready => {
                let unified = &self.state.catalog.unified;
                let msg = if unified.playlists.is_empty() {
                    "No playlists yet - enter a name on the left to create one"
                } else if unified.filtered_playlist_indices.is_empty() {
                    "No playlists match this filter"
                } else {
                    "Select a playlist"
                };
                empty_stage(msg, tokens)
            }
        }
    }

    fn render_playlist_detail(
        &self,
        playlist: &Playlist,
        track_count: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = render_playlist_detail_header(
            playlist,
            track_count,
            self.state.connection.offline_mode,
            tokens,
            cx,
        );
        let rows = self.render_playlist_rows(track_count, tokens, cx);

        div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_hidden()
            .px(px(24.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(div().w_full().flex_shrink_0().child(header))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(rows),
            )
            .into_any_element()
    }

    fn render_playlist_rows(
        &self,
        track_count: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if track_count == 0 {
            return empty_stage("No tracks in this playlist yet", tokens);
        }
        let tok = *tokens;
        let view = cx.entity().downgrade();

        let list = uniform_list("pl-tracks-list", track_count, move |range, _, cx| {
            view.update(cx, |app, cx| {
                let Some((_, tracks)) = app.state.selected_playlist.value() else {
                    return Vec::new();
                };
                let mut rows = Vec::with_capacity(range.len());
                for idx in range {
                    let Some(tr) = tracks.get(idx) else {
                        continue;
                    };
                    let sub = if tr.display_artist.trim().is_empty() {
                        tr.album.clone()
                    } else {
                        tr.display_artist.clone()
                    };
                    rows.push(div().w_full().pb(px(2.0)).child(render_secondary_track_row(
                        app,
                        PL_ROW_IDS,
                        idx,
                        tr,
                        TrackListSource::Playlist,
                        sub,
                        &tok,
                        cx,
                    )));
                }
                rows
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(&self.playlist_scroll);

        smooth_scroll_list(
            &self.playlist_scroll,
            &self.smooth_scrolls.playlist_tracks,
            self.state.reduce_motion,
            list,
        )
    }
}
