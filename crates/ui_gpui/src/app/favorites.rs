//! Starred albums and starred tracks Favorites view with Lumina Stage
//! rounded `10px` sleeves, muted coral favorite icons, and active track glow.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{NavSection, format_duration_ms, format_track_count, join_meta_parts};
use crate::app::widgets::{favorite_icon_button, primary_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_kernel::{Album, FavoriteKind, PlaybackState, Track, TrackId};

impl TimbreApp {
    pub(crate) fn render_favorites_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let fav_albums = self.state.favorite_albums.clone();
        let fav_tracks = self.state.favorite_tracks.clone();
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback_state == PlaybackState::Playing;
        let header = render_favorites_header(&fav_albums, &fav_tracks, &tokens, cx);
        let album_strip = self.render_favorite_albums(&fav_albums, &tokens, cx);
        let track_rows =
            render_favorite_tracks(&fav_tracks, active_id.as_ref(), playing, &tokens, cx);

        div()
            .id("favorites-scroll")
            .size_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .px(px(28.0))
            .pt(px(8.0))
            .pb(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .when_some(header, gpui::ParentElement::child)
                    .when(!fav_albums.is_empty(), |col| {
                        col.child(favorites_section("ALBUMS", album_strip, 10.0, &tokens))
                    })
                    .child(if fav_tracks.is_empty() && fav_albums.is_empty() {
                        div()
                            .py(px(64.0))
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("Star albums or tracks to collect your favorites here")
                            .into_any_element()
                    } else if fav_tracks.is_empty() {
                        div().into_any_element()
                    } else {
                        favorites_section("TRACKS", track_rows, 8.0, &tokens)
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
                    .w(px(164.0))
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .hover(|s| s.bg(tokens.hover_fill))
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.nav = NavSection::Albums;
                        this.state.album_detail_open = true;
                        this.state.grid_showing_detail = true;
                        this.action_select_album(aid.clone(), cx);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        art,
                        al.id.as_str(),
                        &al.name,
                        148.0,
                        10.0,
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

fn render_favorites_header(
    fav_albums: &[Album],
    fav_tracks: &[Track],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> Option<AnyElement> {
    let album_label = if fav_albums.is_empty() {
        String::new()
    } else {
        format!("{} albums", fav_albums.len())
    };
    let track_label = if fav_tracks.is_empty() {
        String::new()
    } else {
        format_track_count(fav_tracks.len())
    };
    let summary = join_meta_parts(&[&album_label, &track_label]);
    if fav_tracks.is_empty() && summary.is_empty() {
        return None;
    }
    let play_favs = fav_tracks.to_vec();
    Some(
        div()
            .flex()
            .items_center()
            .justify_between()
            .pb(px(12.0))
            .border_b_1()
            .border_color(tokens.line)
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child(summary),
            )
            .when(!play_favs.is_empty(), |row| {
                row.child(
                    primary_icon_button("fav-play-all", Icon::Play, "Play Favorites", tokens)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_play_tracks(play_favs.clone(), 0, false, cx);
                        })),
                )
            })
            .into_any_element(),
    )
}

fn favorites_section(
    label: &'static str,
    body: AnyElement,
    gap: f32,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_faint)
                .child(label),
        )
        .child(body)
        .into_any_element()
}

fn render_favorite_tracks(
    fav_tracks: &[Track],
    active_id: Option<&TrackId>,
    playing: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut track_rows = div().w_full().flex().flex_col().gap(px(3.0));
    for (idx, tr) in fav_tracks.iter().enumerate() {
        let queue = fav_tracks.to_vec();
        let tid = tr.id.as_str().to_owned();
        let is_active = active_id == Some(&tr.id);
        let sub = if tr.display_artist.trim().is_empty() {
            tr.album.clone()
        } else {
            tr.display_artist.clone()
        };
        let leading = if is_active {
            render_equalizer_bars(playing, tokens).into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(format!("{:02}", idx + 1))
                .into_any_element()
        };
        track_rows = track_rows.child(
            div()
                .id(SharedString::from(format!("fav-tr-{idx}")))
                .w_full()
                .h(px(44.0))
                .px(px(12.0))
                .rounded(px(8.0))
                .bg(if is_active {
                    tokens.accent_soft_fill
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| {
                    s.bg(if is_active {
                        tokens.accent_soft_fill
                    } else {
                        tokens.hover_fill
                    })
                })
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_play_tracks(queue.clone(), idx, false, cx);
                }))
                .child(
                    div()
                        .w(px(24.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(leading),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.5))
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(tr.title.clone()),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .child_ellipsis(sub),
                )
                .child(
                    favorite_icon_button(
                        SharedString::from(format!("fav-unstar-{idx}")),
                        true,
                        14.0,
                        26.0,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                    })),
                )
                .child(
                    div()
                        .w(px(56.0))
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
