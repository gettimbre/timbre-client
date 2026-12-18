//! Wide `Album Detail` stage inside the content card with `232x232` focal
//! cover rendered immediately from catalog memory, sentence-case `"Album"`
//! kicker, solid `Play`, `control_fill` hero icons, inline Sonora hearts, and
//! quiet release/audio footer.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::hero_flight::{DetailCoverProbe, find_known_album};
use crate::app::layout::content_card_width;
use crate::app::state::{
    LoadPhase, Route, format_album_footer_audio, format_album_runtime, format_track_count,
    join_meta_parts,
};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{empty_stage, primary_icon_button, square_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, canvas, div, prelude::*};
use std::rc::Rc;
use std::time::Instant;
use timbre_client_kernel::{Album, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_album_detail_stage(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card_w = content_card_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        if let Some(detail) = self.state.selected_album.value() {
            let album = &detail.album;
            let tracks = &detail.tracks.items;
            let hero = self.render_album_hero(album, tracks, true, card_w, tokens, cx);
            let track_list = self.render_album_track_list(album, tracks, tokens, cx);
            let footer = render_album_detail_footer(album, tracks, tokens);
            return self.wrap_album_detail_scroll(hero, Some(track_list), footer);
        }

        let phase = self.state.selected_album.phase(Instant::now());
        if let Some(aid) = self.state.selected_album.id()
            && let Some(album) = find_known_album(&self.state, aid)
        {
            let hero = self.render_album_hero(album, &[], false, card_w, tokens, cx);
            let hint = (phase == LoadPhase::Slow).then(|| {
                div()
                    .px(px(12.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .child("Loading tracks...")
                    .into_any_element()
            });
            return self.wrap_album_detail_scroll(hero, hint, None);
        }

        match phase {
            LoadPhase::Grace => div().size_full().into_any_element(),
            LoadPhase::Slow => empty_stage("Loading album...", tokens),
            LoadPhase::Empty | LoadPhase::Ready => empty_stage("Select an album", tokens),
        }
    }

    fn wrap_album_detail_scroll(
        &self,
        hero: AnyElement,
        body: Option<AnyElement>,
        footer: Option<AnyElement>,
    ) -> AnyElement {
        smooth_scroll_div(
            &self.album_detail_scroll,
            &self.smooth_scrolls.album_detail,
            self.state.reduce_motion,
            div()
                .id("album-detail-scroll")
                .track_scroll(&self.album_detail_scroll)
                .size_full()
                .min_w(px(0.0))
                .overflow_y_scroll()
                .px(px(24.0))
                .pt(px(20.0))
                .pb(px(28.0))
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(22.0))
                        .child(hero)
                        .when_some(body, gpui::ParentElement::child)
                        .when_some(footer, gpui::ParentElement::child),
                ),
        )
    }

    fn render_album_hero(
        &self,
        album: &Album,
        tracks: &[Track],
        tracks_loaded: bool,
        card_w: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let hero_side = if card_w < 640.0 {
            164.0
        } else if card_w < 860.0 {
            196.0
        } else {
            232.0
        };
        let hero_gap = if card_w < 640.0 { 18.0 } else { 26.0 };
        let hero_img = self.cover_image(album.cover_art_id.as_ref(), ArtSize::Hero, cx);
        let actions = self.render_album_hero_actions(album, tracks, tracks_loaded, tokens, cx);
        let meta_col = render_album_hero_meta(album, tracks, actions, tokens, cx);
        let hide_static_cover = self
            .state
            .hero_flight
            .as_ref()
            .is_some_and(|f| f.album_id == album.id);
        let probe_slot = Rc::clone(&self.detail_cover_probe);
        let route_gen = self.state.route_gen;
        let probe = canvas(
            move |bounds, _, _| {
                probe_slot.set(DetailCoverProbe {
                    route_gen,
                    valid: true,
                    x: crate::scale::design(bounds.origin.x),
                    y: crate::scale::design(bounds.origin.y),
                    size: crate::scale::design(bounds.size.width),
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();
        let cover_slot = if hide_static_cover {
            div()
                .w(px(hero_side))
                .h(px(hero_side))
                .flex_shrink_0()
                .relative()
                .child(probe)
        } else {
            render_cover_box(
                hero_img,
                album.id.as_str(),
                &album.name,
                hero_side,
                10.0,
                true,
                theme,
                tokens,
            )
            .child(probe)
        };

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_end()
            .gap(px(hero_gap))
            .child(cover_slot)
            .child(meta_col)
            .into_any_element()
    }

    fn render_album_hero_actions(
        &self,
        album: &Album,
        tracks: &[Track],
        tracks_loaded: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let album_fav = self.state.catalog.is_album_favorite(&album.id);
        let is_active_album = self
            .playback
            .active_track()
            .is_some_and(|t| t.album_id == album.id);
        let playing_here =
            is_active_album && self.state.playback.playback_state == PlaybackState::Playing;
        let can_play = tracks_loaded || is_active_album;
        let all_offline = !tracks.is_empty()
            && tracks
                .iter()
                .all(|t| self.state.catalog.offline_track_ids.contains(&t.id));
        let aid_fav = album.id.clone();
        let aid_dl = album.id.clone();

        let play_btn = {
            let btn = primary_icon_button(
                "al-play-btn",
                if playing_here {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                if playing_here { "Pause" } else { "Play" },
                tokens,
            );
            if can_play {
                btn.on_click(cx.listener(move |this, _, _, cx| {
                    if is_active_album {
                        this.action_toggle_play(cx);
                    } else {
                        this.action_play_source(TrackListSource::AlbumDetail, 0, false, cx);
                    }
                }))
            } else {
                btn.opacity(0.45).cursor_default()
            }
        };
        let shuffle_btn = {
            let btn = square_icon_button("al-shf-btn", Icon::Shuffle, false, tokens)
                .tip("Shuffle album", theme);
            if tracks_loaded {
                btn.on_click(cx.listener(|this, _, _, cx| {
                    this.action_play_source(TrackListSource::AlbumDetail, 0, true, cx);
                }))
            } else {
                btn.opacity(0.45).cursor_default()
            }
        };

        let fav_icon = if album_fav {
            Icon::HeartFill
        } else {
            Icon::Heart
        };
        let fav_tip = if album_fav {
            "Remove from favorites"
        } else {
            "Like album"
        };
        let fav_btn = square_icon_button("al-fav-btn", fav_icon, album_fav, tokens)
            .tip(fav_tip, theme)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_toggle_album_favorite(&aid_fav, cx);
            }));
        let dl_btn = (!self.state.connection.offline_mode
            && !tracks.iter().any(|t| t.id.is_remote()))
        .then(|| {
            let dl_icon = if all_offline {
                Icon::Check
            } else {
                Icon::Download
            };
            let dl_tip = if all_offline {
                "Saved offline"
            } else {
                "Download album"
            };
            square_icon_button(
                "al-dl-btn",
                dl_icon,
                all_offline || self.state.connection.busy_downloading,
                tokens,
            )
            .tip(dl_tip, theme)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_download_album(aid_dl.clone(), cx);
            }))
        });

        div()
            .pt(px(12.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(play_btn)
            .child(shuffle_btn)
            .child(fav_btn)
            .when_some(dl_btn, gpui::ParentElement::child)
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
    let count = if tracks.is_empty() {
        usize::try_from(album.song_count).unwrap_or(0)
    } else {
        tracks.len()
    };
    let track_count_str = format_track_count(count);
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
                .font_weight(FontWeight::SEMIBOLD)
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
                    let mut artist_el = div()
                        .id("al-detail-artist")
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_primary);
                    if let Some(ar_id) = primary_artist_id.clone() {
                        artist_el = artist_el
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.82))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate(Route::Artists, Some(window), cx);
                                this.action_select_artist(ar_id.clone(), cx);
                            }));
                    }
                    row.child(artist_el.child(artist_name.clone()))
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
    _album: &Album,
    tracks: &[Track],
    tokens: &ThemeTokens,
) -> Option<AnyElement> {
    let text = tracks
        .first()
        .and_then(|t| format_album_footer_audio(t, false))
        .unwrap_or_default();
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
