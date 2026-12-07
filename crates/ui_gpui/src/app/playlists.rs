//! Borderless `260px` Playlists list with inline create input + solid `+` button,
//! paired with transparent hydrated playlist detail inside the content card.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::album_tracks::{SecondaryRowIds, render_secondary_track_row};
use crate::app::ellipsis::EllipsisExt;
use crate::app::layout::SPLIT_LIST_WIDTH_PX;
use crate::app::motion::EnterFrame;
use crate::app::motion_layer::enter_layer;
use crate::app::state::{format_album_runtime, format_count, format_track_count};
use crate::app::surface::card_page_header;
use crate::app::widgets::{empty_stage, primary_icon_button, square_icon_button, with_tnum};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, uniform_list};
use timbre_client_kernel::{Playlist, PlaylistId, PlaylistSummary};

const PL_ROW_IDS: SecondaryRowIds = SecondaryRowIds {
    row: "pl-tr",
    fav: "pl-tr-fav",
    queue: "pl-tr-q",
};

impl TimbreApp {
    pub(crate) fn render_playlists_view(
        &self,
        detail_frame: Option<EnterFrame>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total = self.state.catalog.playlists.len();
        let count_str = (total > 0).then(|| format_count(total));
        let page_header = card_page_header("Playlists", count_str, None, tokens);

        let left_col = self.render_playlist_sidebar(tokens, cx);
        let detail = if let Some((playlist, tracks)) = self.state.selected_playlist.value() {
            self.render_playlist_detail(playlist, tracks.len(), detail_frame, tokens, cx)
        } else {
            let label = if self.state.selected_playlist.id().is_some() {
                "Loading playlist..."
            } else {
                "Select or create a playlist"
            };
            empty_stage(label, tokens)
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
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .child(left_col)
                    .child(detail),
            )
    }

    fn render_playlist_sidebar(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let selected_id = self.state.selected_playlist.id();
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (idx, pl) in self.state.catalog.playlists.iter().enumerate() {
            list = list.child(render_playlist_list_row(idx, pl, selected_id, tokens, cx));
        }

        div()
            .w(px(SPLIT_LIST_WIDTH_PX))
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
            .child(
                div()
                    .id("pl-list-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(list),
            )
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

    fn render_playlist_detail(
        &self,
        playlist: &Playlist,
        track_count: usize,
        detail_frame: Option<EnterFrame>,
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

        enter_layer(detail_frame)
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
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .flex_shrink_0()
                    .child(header),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .max_w(px(1080.0))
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
        let scroll = self.playlist_scroll.clone();
        let view = cx.entity().downgrade();

        uniform_list("pl-tracks-list", track_count, move |range, _, cx| {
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
        .track_scroll(scroll)
        .into_any_element()
    }
}

fn render_playlist_list_row(
    idx: usize,
    pl: &PlaylistSummary,
    selected_id: Option<&PlaylistId>,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let active = selected_id == Some(&pl.id);
    let pid = pl.id.clone();
    div()
        .id(("pl-row", idx))
        .w_full()
        .h(px(36.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(if active {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .hover(|s| {
            s.bg(if active {
                tokens.active_fill
            } else {
                tokens.hover_fill
            })
        })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_select_playlist(pid.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(tokens.ink_primary)
                .child_ellipsis(pl.name.clone()),
        )
        .child(
            with_tnum(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint),
            )
            .child(format_count(usize::try_from(pl.song_count).unwrap_or(0))),
        )
        .into_any_element()
}

fn render_playlist_detail_header(
    playlist: &Playlist,
    track_count: usize,
    offline_mode: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let del_id = playlist.summary.id.clone();
    let sub = format!(
        "{}  \u{00b7}  {}",
        format_track_count(track_count),
        format_album_runtime(playlist.summary.duration_ms)
    );

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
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
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(playlist.summary.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_faint)
                        .child(sub),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(track_count > 0, |r| {
                    r.child(
                        primary_icon_button("pl-play", Icon::Play, "Play", tokens).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.action_play_source(TrackListSource::Playlist, 0, false, cx);
                            }),
                        ),
                    )
                    .child(
                        square_icon_button("pl-shf", Icon::Shuffle, false, tokens).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.action_play_source(TrackListSource::Playlist, 0, true, cx);
                            }),
                        ),
                    )
                })
                .when(!offline_mode, |r| {
                    r.child(
                        square_icon_button("pl-del", Icon::Close, false, tokens).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.action_delete_playlist(del_id.clone(), cx);
                            }),
                        ),
                    )
                }),
        )
        .into_any_element()
}
