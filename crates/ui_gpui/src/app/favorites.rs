//! Starred albums and starred tracks Favorites view with generative slipcase
//! covers and SVG favorite icons.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{NavSection, format_duration_ms, format_track_count};
use crate::app::widgets::{borderless_icon_button, primary_icon_button};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_kernel::{Album, FavoriteKind, Track};

impl TimbreApp {
    pub(crate) fn render_favorites_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let fav_albums = self.state.favorite_albums.clone();
        let fav_tracks = self.state.favorite_tracks.clone();
        let album_strip = self.render_favorite_albums(&fav_albums, &tokens, cx);
        let track_rows = render_favorite_tracks(&fav_tracks, &tokens, cx);
        let play_favs = fav_tracks.clone();

        div()
            .id("favorites-scroll")
            .size_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .px(px(28.0))
            .py(px(24.0))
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
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.ink_primary)
                                    .child("Favorites"),
                            )
                            .when(!play_favs.is_empty(), |row| {
                                row.child(
                                    primary_icon_button(
                                        "fav-play-all",
                                        Icon::Play,
                                        "Play Favorites",
                                        &tokens,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.action_play_tracks(
                                                play_favs.clone(),
                                                0,
                                                false,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            }),
                    )
                    .when(!fav_albums.is_empty(), |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.ink_faint)
                                        .child("ALBUMS"),
                                )
                                .child(album_strip),
                        )
                    })
                    .child(if fav_tracks.is_empty() && fav_albums.is_empty() {
                        div()
                            .py(px(40.0))
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("Star albums or tracks to collect your favorites here")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_faint)
                                    .child("TRACKS"),
                            )
                            .child(track_rows)
                            .into_any_element()
                    }),
            )
    }

    fn render_favorite_albums(
        &mut self,
        fav_albums: &[Album],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let mut album_strip = div().flex().flex_wrap().gap(px(14.0));
        for (idx, al) in fav_albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), false, cx);
            let aid = al.id.clone();
            let sub = if al.display_artist.trim().is_empty() {
                format_track_count(usize::try_from(al.song_count).unwrap_or(0))
            } else {
                al.display_artist.clone()
            };
            album_strip = album_strip.child(
                div()
                    .id(SharedString::from(format!("fav-al-{idx}")))
                    .w(px(152.0))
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
                        &al.name,
                        140.0,
                        3.0,
                        false,
                        theme,
                        tokens,
                    ))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(al.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            );
        }
        album_strip.into_any_element()
    }
}

fn render_favorite_tracks(
    fav_tracks: &[Track],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut track_rows = div().w_full().flex().flex_col().gap(px(2.0));
    for (idx, tr) in fav_tracks.iter().enumerate() {
        let queue = fav_tracks.to_vec();
        let tid = tr.id.as_str().to_owned();
        let sub = if tr.display_artist.trim().is_empty() {
            tr.album.clone()
        } else {
            tr.display_artist.clone()
        };
        track_rows = track_rows.child(
            div()
                .id(SharedString::from(format!("fav-tr-{idx}")))
                .w_full()
                .h(px(40.0))
                .px(px(10.0))
                .rounded(px(2.0))
                .hover(|s| s.bg(tokens.hover_fill))
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_play_tracks(queue.clone(), idx, false, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(tr.title.clone()),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .child_ellipsis(sub),
                )
                .child(
                    borderless_icon_button(
                        SharedString::from(format!("fav-unstar-{idx}")),
                        Icon::HeartFill,
                        14.0,
                        26.0,
                        true,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                    })),
                )
                .child(
                    div()
                        .w(px(48.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child(format_duration_ms(tr.duration_ms)),
                ),
        );
    }
    track_rows.into_any_element()
}
