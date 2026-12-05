//! Ultrawide-ergonomic (`max-w: 1160px`, left-aligned) Album Detail hero
//! using a unified Round 5 asymmetric cover-on-left layout for both real
//! artwork and generative Swiss sleeves.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{
    NavSection, format_album_runtime, format_audio_tag, format_track_count, join_meta_parts,
};
use crate::app::widgets::{format_tag_badge, primary_icon_button, square_icon_button};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use timbre_client_kernel::{Album, FavoriteKind, Track};

impl TimbreApp {
    pub(crate) fn render_album_detail_stage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = tokens_for(self.state.theme);
        let Some(detail) = self.state.selected_album.clone() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Select an album"),
                )
                .into_any_element();
        };

        let album = detail.album;
        let tracks = detail.tracks.items;
        let hero = self.render_album_hero(&album, &tracks, &tokens, cx);
        let track_list = self.render_album_track_list(&album, &tracks, &tokens, cx);

        div()
            .id("album-detail-scroll")
            .size_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .px(px(28.0))
            .py(px(24.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1160.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(hero)
                    .child(track_list),
            )
            .into_any_element()
    }

    fn render_album_hero(
        &mut self,
        album: &Album,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let hero_img = self.cover_image(album.cover_art_id.as_ref(), true, cx);
        let audio_tag = tracks.first().and_then(|t| format_audio_tag(t, false));
        let actions = self.render_album_hero_actions(album, tracks, audio_tag, tokens, cx);
        let meta_col = render_album_hero_meta(album, tracks, actions, tokens, cx);

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_end()
            .gap(px(24.0))
            .pb(px(22.0))
            .border_b_1()
            .border_color(tokens.line)
            .child(render_cover_box(
                hero_img,
                album.id.as_str(),
                &album.name,
                156.0,
                4.0,
                true,
                theme,
                tokens,
            ))
            .child(meta_col)
            .into_any_element()
    }

    fn render_album_hero_actions(
        &self,
        album: &Album,
        tracks: &[Track],
        audio_tag: Option<String>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album_fav = self.is_favorite(FavoriteKind::Album, album.id.as_str());
        let all_offline = !tracks.is_empty()
            && tracks
                .iter()
                .all(|t| self.state.offline_track_ids.contains(&t.id));
        let tracks_play = tracks.to_vec();
        let tracks_shf = tracks.to_vec();
        let aid_fav = album.id.as_str().to_owned();
        let aid_dl = album.id.clone();

        div()
            .pt(px(8.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                primary_icon_button("al-play-btn", Icon::Play, "Play", tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_play_tracks(tracks_play.clone(), 0, false, cx);
                    }),
                ),
            )
            .child(
                square_icon_button("al-shf-btn", Icon::Shuffle, false, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_play_tracks(tracks_shf.clone(), 0, true, cx);
                    }),
                ),
            )
            .child(
                square_icon_button(
                    "al-fav-btn",
                    if album_fav {
                        Icon::HeartFill
                    } else {
                        Icon::Heart
                    },
                    album_fav,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_toggle_favorite(FavoriteKind::Album, aid_fav.clone(), cx);
                })),
            )
            .when(!self.state.offline_mode, |row| {
                let dl_icon = if all_offline {
                    Icon::Check
                } else {
                    Icon::Download
                };
                row.child(
                    square_icon_button(
                        "al-dl-btn",
                        dl_icon,
                        all_offline || self.state.busy_downloading,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_download_album(aid_dl.clone(), cx);
                    })),
                )
            })
            .when_some(audio_tag, |row, tag| {
                row.child(format_tag_badge(&tag, tokens))
            })
            .into_any_element()
    }
}

fn render_album_hero_meta(
    album: &Album,
    tracks: &[Track],
    actions: AnyElement,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let track_count_str = format_track_count(tracks.len());
    let runtime_str = format_album_runtime(album.duration_ms);
    let year_str = album.year.map_or_default(|y| y.to_string());
    let genre_str = album
        .genres
        .first()
        .map_or("", String::as_str)
        .to_ascii_uppercase();
    let eyebrow = join_meta_parts(&["ALBUM", &genre_str]);

    let primary_artist_id = album.credits.first().map(|c| c.artist_id.clone());
    let artist_name = album.display_artist.trim().to_owned();
    let sub_parts = join_meta_parts(&[&year_str, &track_count_str, &runtime_str]);
    let suffix = if artist_name.is_empty() {
        sub_parts
    } else if sub_parts.is_empty() {
        String::new()
    } else {
        format!("\u{00b7}  {sub_parts}")
    };

    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_secondary)
                .child_ellipsis(eyebrow),
        )
        .child(
            div()
                .text_size(px(30.0))
                .line_height(px(35.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.ink_primary)
                .child(album.name.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .when(!artist_name.is_empty(), |row| {
                    row.child(
                        div()
                            .id("al-detail-artist")
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_secondary)
                            .cursor_pointer()
                            .hover(|s| s.text_color(tokens.ink_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ar_id) = primary_artist_id.clone() {
                                    this.state.nav = NavSection::Artists;
                                    this.action_select_artist(ar_id, cx);
                                    cx.notify();
                                }
                            }))
                            .child(artist_name.clone()),
                    )
                })
                .when(!suffix.is_empty(), |row| {
                    row.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_faint)
                            .child(suffix),
                    )
                }),
        )
        .child(actions)
        .into_any_element()
}
