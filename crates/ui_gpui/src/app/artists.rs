//! Virtualized Artists list paired with Artist Detail (albums + tracks).

use crate::app::TimbreApp;
use crate::app::state::{NavSection, format_duration_ms};
use crate::app::widgets::{primary_button, render_cover_box};
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px, uniform_list};
use timbre_client_kernel::{Album, ArtistDetail, Track};

impl TimbreApp {
    pub(crate) fn render_artists_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let left_list = self.render_artists_list(tokens, cx);
        let detail_stage = match self.state.selected_artist.clone() {
            Some((detail, tracks)) => self.render_artist_detail(detail, &tracks, tokens, cx),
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
                        .child("Select an artist"),
                )
                .into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .child(left_list)
            .child(detail_stage)
    }

    fn render_artists_list(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let artists = self.state.artists.clone();
        let selected_id = self.state.selected_artist_id.clone();
        let total = artists.len();
        let scroll = self.artists_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .w(px(300.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .p(px(6.0))
            .child(
                uniform_list("artists-uniform-list", total, move |range, _window, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(artist) = artists.get(idx) else {
                            continue;
                        };
                        let active = selected_id.as_ref() == Some(&artist.id);
                        let ar_id = artist.id.clone();
                        let v_click = view.clone();
                        out.push(
                            div()
                                .id(SharedString::from(format!("ar-row-{idx}")))
                                .h(px(42.0))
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
                                .on_click(move |_, _, cx| {
                                    let _ = v_click.update(cx, |app, cx| {
                                        app.action_select_artist(ar_id.clone(), cx);
                                    });
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_xs()
                                        .text_color(tokens.ink_primary)
                                        .truncate()
                                        .child(artist.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(tokens.ink_faint)
                                        .child(format!("{} al", artist.album_count)),
                                ),
                        );
                    }
                    out
                })
                .size_full()
                .track_scroll(scroll),
            )
            .into_any_element()
    }

    fn render_artist_detail(
        &mut self,
        detail: ArtistDetail,
        tracks: &[Track],
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let albums_row = self.render_artist_albums(&detail.albums.items, tokens, cx);
        let tracks_col = render_artist_tracks(tracks, tokens, cx);
        let play_all = tracks.to_vec();

        div()
            .id("artist-detail-scroll")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .p(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1160.0))
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb(px(14.0))
                            .border_b_1()
                            .border_color(tokens.line)
                            .child(
                                div()
                                    .text_xl()
                                    .text_color(tokens.ink_primary)
                                    .child(detail.artist.name),
                            )
                            .when(!play_all.is_empty(), |row| {
                                row.child(
                                    primary_button("ar-play-all", "Play Artist", tokens).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.action_play_tracks(play_all.clone(), 0, false, cx);
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(div().text_xs().text_color(tokens.ink_faint).child("Albums"))
                            .child(albums_row),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(div().text_xs().text_color(tokens.ink_faint).child("Tracks"))
                            .child(tracks_col),
                    ),
            )
            .into_any_element()
    }

    fn render_artist_albums(
        &mut self,
        albums: &[Album],
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut albums_row = div().flex().flex_wrap().gap(px(14.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), false, cx);
            let aid = al.id.clone();
            albums_row = albums_row.child(
                div()
                    .id(SharedString::from(format!("ar-al-{idx}")))
                    .w(px(148.0))
                    .p(px(6.0))
                    .rounded(px(4.0))
                    .hover(|s| s.bg(tokens.hover_fill))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.nav = NavSection::Albums;
                        this.state.grid_showing_detail = true;
                        this.action_select_album(aid.clone(), cx);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        art,
                        al.id.as_str(),
                        136.0,
                        2.0,
                        false,
                        tokens,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .truncate()
                            .child(al.name.clone()),
                    ),
            );
        }
        albums_row.into_any_element()
    }
}

fn render_artist_tracks(
    tracks: &[Track],
    tokens: ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut tracks_col = div().flex().flex_col().gap(px(2.0));
    for (idx, tr) in tracks.iter().enumerate() {
        let queue = tracks.to_vec();
        tracks_col = tracks_col.child(
            div()
                .id(SharedString::from(format!("ar-tr-{idx}")))
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(2.0))
                .hover(|s| s.bg(tokens.hover_fill))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_play_tracks(queue.clone(), idx, false, cx);
                }))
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
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .truncate()
                        .child(tr.album.clone()),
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
    tracks_col.into_any_element()
}
