//! Playlists sidebar, inline create input, delete button, and hydrated track detail.

use crate::app::TimbreApp;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{primary_button, secondary_button};
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use timbre_client_kernel::{Playlist, Track};

impl TimbreApp {
    pub(crate) fn render_playlists_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let left_col = self.render_playlist_sidebar(tokens, cx);
        let detail = match &self.state.selected_playlist {
            Some((playlist, tracks)) => self.render_playlist_detail(playlist, tracks, tokens, cx),
            None => div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Select or create a playlist"),
                )
                .into_any_element(),
        };

        div().size_full().flex().child(left_col).child(detail)
    }

    fn render_playlist_sidebar(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let selected_id = self.state.selected_playlist_id.clone();
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (idx, pl) in self.state.playlists.iter().enumerate() {
            let active = selected_id.as_ref() == Some(&pl.id);
            let pid = pl.id.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("pl-row-{idx}")))
                    .h(px(38.0))
                    .px(px(10.0))
                    .rounded(px(2.0))
                    .border_l_2()
                    .border_color(if active {
                        tokens.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if active {
                        tokens.active_fill
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(tokens.hover_fill))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_select_playlist(pid.clone(), cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .truncate()
                            .child(pl.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child(pl.song_count.to_string()),
                    ),
            );
        }

        div()
            .w(px(268.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(!self.state.offline_mode, |col| {
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().flex_1().child(self.new_playlist_input.clone()))
                        .child(
                            primary_button("pl-create-btn", "+", tokens)
                                .w(px(34.0))
                                .h(px(36.0))
                                .px(px(0.0))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.action_create_playlist(cx)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .id("pl-list-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_playlist_detail(
        &self,
        playlist: &Playlist,
        tracks: &[Track],
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let play_all = tracks.to_vec();
        let shf_all = tracks.to_vec();
        let del_id = playlist.summary.id.clone();
        let rows = render_playlist_rows(tracks, tokens, cx);

        div()
            .id("pl-detail-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .p(px(28.0))
            .child(
                div()
                    .max_w(px(1160.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .pb(px(14.0))
                            .border_b_1()
                            .border_color(tokens.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_xl()
                                            .text_color(tokens.ink_primary)
                                            .child(playlist.summary.name.clone()),
                                    )
                                    .child(div().text_xs().text_color(tokens.ink_faint).child(
                                        format!(
                                            "{} tracks - {}",
                                            tracks.len(),
                                            format_duration_ms(playlist.summary.duration_ms)
                                        ),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(!play_all.is_empty(), |r| {
                                        r.child(primary_button("pl-play", "Play", tokens).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.action_play_tracks(
                                                    play_all.clone(),
                                                    0,
                                                    false,
                                                    cx,
                                                );
                                            }),
                                        ))
                                        .child(
                                            secondary_button("pl-shf", "Shuffle", false, tokens)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.action_play_tracks(
                                                        shf_all.clone(),
                                                        0,
                                                        true,
                                                        cx,
                                                    );
                                                })),
                                        )
                                    })
                                    .when(!self.state.offline_mode, |r| {
                                        r.child(
                                            secondary_button("pl-del", "Delete", false, tokens)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.action_delete_playlist(del_id.clone(), cx);
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .child(rows),
            )
            .into_any_element()
    }
}

fn render_playlist_rows(
    tracks: &[Track],
    tokens: ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut rows = div().flex().flex_col().gap(px(2.0));
    for (idx, tr) in tracks.iter().enumerate() {
        let q = tracks.to_vec();
        rows = rows.child(
            div()
                .id(SharedString::from(format!("pl-tr-{idx}")))
                .h(px(38.0))
                .px(px(10.0))
                .rounded(px(2.0))
                .hover(|s| s.bg(tokens.hover_fill))
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_play_tracks(q.clone(), idx, false, cx);
                }))
                .child(
                    div()
                        .w(px(24.0))
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child(format!("{}", idx + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_xs()
                        .text_color(tokens.ink_primary)
                        .truncate()
                        .child(tr.title.clone()),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .truncate()
                        .child(tr.display_artist.clone()),
                )
                .child(
                    div()
                        .w(px(44.0))
                        .text_right()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child(format_duration_ms(tr.duration_ms)),
                ),
        );
    }
    rows.into_any_element()
}
