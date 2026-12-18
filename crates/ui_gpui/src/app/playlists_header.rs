//! Playlist sidebar list rows and detail header extracted from `playlists.rs`.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_album_runtime, format_count, format_track_count};
use crate::app::widgets::{primary_icon_button, square_icon_button, with_tnum};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::{Playlist, PlaylistId, PlaylistSummary};

pub(crate) fn render_playlist_list_row(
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

pub(crate) fn render_playlist_detail_header(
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
                        .font_weight(FontWeight::SEMIBOLD)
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
