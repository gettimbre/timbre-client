//! Ultrawide-ergonomic (`max-w: 1160px`, left-aligned) Album Detail stage with
//! cover sleeve, subtle format tag, Play/Shuffle/Favorite/Download Offline,
//! multi-disc headers (`disc_titles`), and track rows with active 3-bar equalizer.

use crate::app::TimbreApp;
use crate::app::state::{NavSection, format_audio_tag, format_duration_ms};
use crate::app::widgets::{
    format_tag_badge, primary_button, render_cover_box, render_equalizer_bars, secondary_button,
};
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use std::collections::HashSet;
use timbre_client_kernel::{Album, FavoriteKind, PlaybackState, Track, TrackId};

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
        let hero = self.render_album_hero(&album, &tracks, tokens, cx);
        let track_list = self.render_album_track_list(&album, &tracks, tokens, cx);

        div()
            .id("album-detail-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(px(28.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1160.0))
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
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero_img = self.cover_image(album.cover_art_id.as_ref(), true, cx);
        let audio_tag = tracks.first().and_then(|t| format_audio_tag(t, false));
        let meta_line = match album.year {
            Some(year) => format!(
                "{year}  -  {} tracks  -  {}",
                tracks.len(),
                format_duration_ms(album.duration_ms)
            ),
            None => format!(
                "{} tracks  -  {}",
                tracks.len(),
                format_duration_ms(album.duration_ms)
            ),
        };
        let primary_artist_id = album.credits.first().map(|c| c.artist_id.clone());
        let actions = self.render_album_hero_actions(album, tracks, tokens, cx);

        div()
            .flex()
            .items_end()
            .gap(px(24.0))
            .pb(px(20.0))
            .border_b_1()
            .border_color(tokens.line)
            .child(render_cover_box(
                hero_img,
                album.id.as_str(),
                164.0,
                4.0,
                true,
                tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when_some(audio_tag, |col, tag| {
                        col.child(div().flex().child(format_tag_badge(&tag, tokens)))
                    })
                    .child(
                        div()
                            .text_xl()
                            .text_color(tokens.ink_primary)
                            .truncate()
                            .child(album.name.clone()),
                    )
                    .child(
                        div()
                            .id("al-detail-artist")
                            .text_sm()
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
                            .child(album.display_artist.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child(meta_line),
                    )
                    .child(actions),
            )
            .into_any_element()
    }

    fn render_album_hero_actions(
        &self,
        album: &Album,
        tracks: &[Track],
        tokens: ThemeTokens,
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
            .pt(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                primary_button("al-play-btn", "Play", tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.action_play_tracks(tracks_play.clone(), 0, false, cx);
                    },
                )),
            )
            .child(
                secondary_button("al-shf-btn", "Shuffle", false, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.action_play_tracks(tracks_shf.clone(), 0, true, cx);
                    },
                )),
            )
            .child(
                secondary_button(
                    "al-fav-btn",
                    if album_fav { "Favorited" } else { "Favorite" },
                    album_fav,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_toggle_favorite(FavoriteKind::Album, aid_fav.clone(), cx);
                })),
            )
            .when(!self.state.offline_mode, |row| {
                row.child(
                    secondary_button(
                        "al-dl-btn",
                        if all_offline {
                            "Downloaded"
                        } else if self.state.busy_downloading {
                            "Downloading..."
                        } else {
                            "Download Offline"
                        },
                        all_offline,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_download_album(aid_dl.clone(), cx);
                    })),
                )
            })
            .into_any_element()
    }

    fn render_album_track_list(
        &self,
        album: &Album,
        tracks: &[Track],
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback_state == PlaybackState::Playing;
        let distinct_discs: usize = tracks
            .iter()
            .map(|t| t.disc_number.unwrap_or(1))
            .collect::<HashSet<_>>()
            .len();
        let show_discs = distinct_discs > 1 || !album.disc_titles.is_empty();

        let mut track_list = div().flex().flex_col().gap(px(2.0)).pt(px(14.0));
        let mut last_disc: Option<u32> = None;

        for (idx, track) in tracks.iter().enumerate() {
            let disc_no = track.disc_number.unwrap_or(1);
            if show_discs && last_disc != Some(disc_no) {
                last_disc = Some(disc_no);
                let subtitle = album
                    .disc_titles
                    .iter()
                    .find(|d| d.disc == disc_no)
                    .map_or_else(
                        || format!("Disc {disc_no}"),
                        |d| format!("Disc {disc_no} - {}", d.title),
                    );
                track_list = track_list.child(
                    div()
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .px(px(10.0))
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child(subtitle),
                );
            }
            track_list = track_list.child(self.render_album_track_row(
                idx,
                track,
                tracks,
                active_track_id.as_ref(),
                playing,
                tokens,
                cx,
            ));
        }
        track_list.into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "renders one album track row with active equalizer, queue, and favorite buttons"
    )]
    fn render_album_track_row(
        &self,
        idx: usize,
        track: &Track,
        tracks: &[Track],
        active_track_id: Option<&TrackId>,
        playing: bool,
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_active = active_track_id == Some(&track.id);
        let is_fav = self.is_favorite(FavoriteKind::Track, track.id.as_str());
        let all_tracks = tracks.to_vec();
        let tr_add = track.clone();
        let tid_fav = track.id.as_str().to_owned();
        let num_label = track
            .track_number
            .map_or_else(|| format!("{}", idx + 1), |n| n.to_string());

        div()
            .id(SharedString::from(format!("al-tr-{idx}")))
            .h(px(38.0))
            .px(px(10.0))
            .rounded(px(2.0))
            .border_l_2()
            .border_color(if is_active {
                tokens.accent
            } else {
                gpui::transparent_black()
            })
            .bg(if is_active {
                tokens.active_fill
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(tokens.hover_fill))
            .flex()
            .items_center()
            .gap(px(12.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_tracks(all_tracks.clone(), idx, false, cx);
            }))
            .child(
                div()
                    .w(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if is_active {
                        render_equalizer_bars(playing, tokens).into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child(num_label)
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_xs()
                    .text_color(if is_active {
                        tokens.ink_primary
                    } else {
                        tokens.ink_secondary
                    })
                    .truncate()
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .id(SharedString::from(format!("al-tr-q-{idx}")))
                    .px(px(6.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .hover(|s| s.text_color(tokens.ink_primary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_add_to_queue(tr_add.clone(), cx);
                    }))
                    .child("+Q"),
            )
            .child(
                div()
                    .id(SharedString::from(format!("al-tr-fav-{idx}")))
                    .px(px(6.0))
                    .text_xs()
                    .text_color(if is_fav {
                        tokens.accent
                    } else {
                        tokens.ink_faint
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_toggle_favorite(FavoriteKind::Track, tid_fav.clone(), cx);
                    }))
                    .child(if is_fav { "*" } else { "+" }),
            )
            .child(
                div()
                    .w(px(44.0))
                    .text_right()
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .child(format_duration_ms(track.duration_ms)),
            )
            .into_any_element()
    }
}
