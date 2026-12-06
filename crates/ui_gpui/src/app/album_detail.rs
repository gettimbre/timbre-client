//! Wide `Album Detail` stage inside the content card with `232x232` focal
//! cover, sentence-case `"Album"` kicker, solid `Play`, `control_fill` hero
//! icons, inline Sonora hearts, and quiet release/audio footer.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::state::{
    NavSection, format_album_footer_audio, format_album_runtime, format_track_count,
    join_meta_parts,
};
use crate::app::widgets::{primary_icon_button, square_icon_button};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use timbre_client_kernel::{Album, FavoriteKind, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_album_detail_stage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.theme_tokens(cx);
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
        let footer = render_album_detail_footer(&album, &tracks, &tokens);

        div()
            .id("album-detail-scroll")
            .size_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .px(px(24.0))
            .pt(px(20.0))
            .pb(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(880.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(hero)
                    .child(track_list)
                    .when_some(footer, gpui::ParentElement::child),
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
        let hero_img = self.cover_image(album.cover_art_id.as_ref(), ArtSize::Hero, cx);
        let actions = self.render_album_hero_actions(album, tracks, tokens, cx);
        let meta_col = render_album_hero_meta(album, tracks, actions, tokens, cx);

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_end()
            .gap(px(26.0))
            .child(render_cover_box(
                hero_img,
                album.id.as_str(),
                &album.name,
                232.0,
                10.0,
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
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album_fav = self.is_favorite(FavoriteKind::Album, album.id.as_str());
        let is_active_album = self
            .playback
            .active_track()
            .is_some_and(|t| t.album_id == album.id);
        let playing_here = is_active_album && self.state.playback_state == PlaybackState::Playing;
        let all_offline = !tracks.is_empty()
            && tracks
                .iter()
                .all(|t| self.state.offline_track_ids.contains(&t.id));
        let tracks_play = tracks.to_vec();
        let tracks_shf = tracks.to_vec();
        let aid_fav = album.id.as_str().to_owned();
        let aid_dl = album.id.clone();

        div()
            .pt(px(12.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                primary_icon_button(
                    "al-play-btn",
                    if playing_here {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    if playing_here { "Pause" } else { "Play" },
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_active_album {
                        this.action_toggle_play(cx);
                    } else {
                        this.action_play_tracks(tracks_play.clone(), 0, false, cx);
                    }
                })),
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
        .pb(px(2.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_secondary)
                .child("Album"),
        )
        .child(
            div()
                .text_size(px(32.0))
                .line_height(px(36.0))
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
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.82))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ar_id) = primary_artist_id.clone() {
                                    this.state.nav = NavSection::Artists;
                                    this.state.album_detail_open = false;
                                    this.state.grid_showing_detail = false;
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
                            .text_size(px(13.0))
                            .text_color(tokens.ink_secondary)
                            .child(suffix),
                    )
                }),
        )
        .child(actions)
        .into_any_element()
}

fn render_album_detail_footer(
    album: &Album,
    tracks: &[Track],
    tokens: &ThemeTokens,
) -> Option<AnyElement> {
    let released = album.year.map_or_default(|y| format!("Released {y}"));
    let audio = tracks
        .first()
        .and_then(|t| format_album_footer_audio(t, false))
        .unwrap_or_default();
    let text = join_meta_parts(&[&released, &audio]);
    if text.is_empty() {
        return None;
    }
    Some(
        div()
            .pt(px(6.0))
            .px(px(12.0))
            .text_size(px(12.0))
            .text_color(tokens.ink_faint)
            .child(text)
            .into_any_element(),
    )
}
