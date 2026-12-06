//! Starred albums and starred tracks Favorites view with `card_page_header`,
//! gallery album cards, muted coral favorite icons, and active track glow.

use crate::app::TimbreApp;
use crate::app::album_tracks::render_secondary_track_row;
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::state::{format_album_count, format_track_count, join_meta_parts};
use crate::app::surface::card_page_header;
use crate::app::widgets::primary_icon_button;
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px};
use timbre_client_kernel::{Album, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_favorites_view(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let fav_albums = self.state.favorite_albums.clone();
        let fav_tracks = self.state.favorite_tracks.clone();
        let summary = favorites_summary(&fav_albums, &fav_tracks);
        let right_slot = render_favorites_action(&fav_tracks, &tokens, cx);
        let page_header = card_page_header("Favorites", summary, right_slot, &tokens);

        let album_strip = self.render_favorite_albums(&fav_albums, window, &tokens, cx);
        let track_rows = render_favorite_tracks(self, &fav_tracks, &tokens, cx);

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
                    .id("favorites-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pt(px(4.0))
                    .pb(px(28.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1080.0))
                            .flex()
                            .flex_col()
                            .gap(px(24.0))
                            .when(!fav_albums.is_empty(), |col| {
                                col.child(favorites_section("Albums", album_strip, 14.0, &tokens))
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
                                favorites_section("Tracks", track_rows, 8.0, &tokens)
                            }),
                    ),
            )
    }

    fn render_favorite_albums(
        &mut self,
        fav_albums: &[Album],
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback_state == PlaybackState::Playing;
        let vp_w = f32::from(window.viewport_size().width);
        let sidebar_w = if self.state.sidebar_open { 232.0 } else { 8.0 };
        let drawer_w = if self.state.right_drawer_open {
            308.0
        } else {
            0.0
        };
        let avail_w = (vp_w - sidebar_w - drawer_w - 8.0 - 48.0).max(176.0);
        let cover_side = ((avail_w - 4.0 * 24.0) / 5.0).clamp(176.0, 212.0);
        let view = cx.entity().downgrade();

        let mut album_strip = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in fav_albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            album_strip = album_strip.child(render_gallery_album_card(
                "fav-al",
                idx,
                &GalleryCardArgs {
                    album: al,
                    art,
                    cover_side,
                    is_active_album: is_active,
                    is_playing,
                    theme,
                    tokens,
                    view: &view,
                },
            ));
        }
        album_strip.into_any_element()
    }
}

fn favorites_summary(fav_albums: &[Album], fav_tracks: &[Track]) -> Option<String> {
    let album_label = if fav_albums.is_empty() {
        String::new()
    } else {
        format_album_count(fav_albums.len())
    };
    let track_label = if fav_tracks.is_empty() {
        String::new()
    } else {
        format_track_count(fav_tracks.len())
    };
    let summary = join_meta_parts(&[&album_label, &track_label]);
    (!summary.is_empty()).then_some(summary)
}

fn render_favorites_action(
    fav_tracks: &[Track],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> Option<AnyElement> {
    if fav_tracks.is_empty() {
        return None;
    }
    let play_favs = fav_tracks.to_vec();
    Some(
        primary_icon_button("fav-play-all", Icon::Play, "Play favorites", tokens)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_tracks(play_favs.clone(), 0, false, cx);
            }))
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
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_primary)
                .child(label),
        )
        .child(body)
        .into_any_element()
}

fn render_favorite_tracks(
    app: &TimbreApp,
    fav_tracks: &[Track],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut track_rows = div().w_full().flex().flex_col().gap(px(2.0));
    for (idx, tr) in fav_tracks.iter().enumerate() {
        let sub = if tr.display_artist.trim().is_empty() {
            tr.album.clone()
        } else {
            tr.display_artist.clone()
        };
        track_rows = track_rows.child(render_secondary_track_row(
            app, "fav-tr", idx, tr, fav_tracks, sub, tokens, cx,
        ));
    }
    track_rows.into_any_element()
}
