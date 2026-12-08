//! Starred albums and starred tracks Favorites view with `card_page_header`,
//! gallery album cards, muted coral favorite icons, and active track glow.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::album_tracks::{SecondaryRowIds, render_secondary_track_row};
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::layout::{CONTENT_MAX_W_PX, content_card_inner_width};
use crate::app::state::{format_album_count, format_track_count, join_meta_parts};
use crate::app::surface::card_page_header;
use crate::app::widgets::{primary_icon_button, titled_section};
use crate::icons::{Icon, icon};
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use timbre_client_kernel::{Album, PlaybackState, Track};

const FAVORITE_TRACK_IDS: SecondaryRowIds = SecondaryRowIds {
    row: "fav-tr",
    fav: "fav-tr-fav",
    queue: "fav-tr-q",
};

impl TimbreApp {
    pub(crate) fn render_favorites_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fav_albums = &self.state.catalog.favorite_albums;
        let fav_tracks = &self.state.catalog.favorite_tracks;
        let summary = favorites_summary(fav_albums, fav_tracks);
        let right_slot = render_favorites_action(!fav_tracks.is_empty(), tokens, cx);
        let page_header = card_page_header("Favorites", summary, right_slot, tokens);

        if fav_tracks.is_empty() && fav_albums.is_empty() {
            return div()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(page_header)
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.0))
                        .child(icon(Icon::Heart, 22.0, tokens.ink_faint))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(tokens.ink_faint)
                                .child("Like albums or tracks to collect your favorites here"),
                        ),
                );
        }

        let album_strip = self.render_favorite_albums(fav_albums, window, tokens, cx);
        let track_rows = render_favorite_tracks(self, fav_tracks, tokens, cx);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page_header)
            .child(smooth_scroll_div(
                &self.favorites_scroll,
                &self.smooth_scrolls.favorites,
                self.state.reduce_motion,
                div()
                    .id("favorites-scroll")
                    .track_scroll(&self.favorites_scroll)
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pt(px(4.0))
                    .pb(px(28.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(CONTENT_MAX_W_PX))
                            .flex()
                            .flex_col()
                            .gap(px(24.0))
                            .when(!fav_albums.is_empty(), |col| {
                                col.child(titled_section("Albums", album_strip, 14.0, tokens))
                            })
                            .when(!fav_tracks.is_empty(), |col| {
                                col.child(titled_section("Tracks", track_rows, 8.0, tokens))
                            }),
                    ),
            ))
    }

    fn render_favorite_albums(
        &self,
        fav_albums: &[Album],
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let avail_w = content_card_inner_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let cover_side = ((avail_w - 4.0 * 24.0) / 5.0).clamp(176.0, 212.0);
        let view = cx.entity().downgrade();

        let mut album_strip = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in fav_albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            album_strip = album_strip.child(render_gallery_album_card(
                "fav-al",
                "fav-al-play",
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
    has_tracks: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> Option<AnyElement> {
    if !has_tracks {
        return None;
    }
    Some(
        primary_icon_button("fav-play-all", Icon::Play, "Play favorites", tokens)
            .on_click(cx.listener(|this, _, _, cx| {
                this.action_play_source(TrackListSource::Favorites, 0, false, cx);
            }))
            .into_any_element(),
    )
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
            app,
            FAVORITE_TRACK_IDS,
            idx,
            tr,
            TrackListSource::Favorites,
            sub,
            tokens,
            cx,
        ));
    }
    track_rows.into_any_element()
}
