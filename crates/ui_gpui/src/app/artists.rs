//! Borderless `260px` Artists list paired with transparent Artist Detail
//! inside the content card (`36px` rows, sentence-case headings, gallery cards).

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::album_tracks::{SecondaryRowIds, render_secondary_track_row};
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::artists_header::artist_display_name;
use crate::app::ellipsis::EllipsisExt;
use crate::app::layout::{
    CARD_INNER_PAD_X_PX, CONTENT_MAX_W_PX, SPLIT_LIST_WIDTH_PX, artist_album_grid_side,
    content_card_inner_width,
};
use crate::app::state::{LoadPhase, format_album_count, format_count};
use crate::app::surface::card_page_header;
use crate::app::widgets::{empty_stage, titled_section, with_tnum};
use crate::smooth_scroll::{smooth_scroll_div, smooth_scroll_list};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, WeakEntity, Window, div, prelude::*, px, uniform_list,
};
use std::sync::Arc;
use std::time::Instant;
use timbre_client_kernel::{Album, Artist, ArtistDetail, ArtistId, PlaybackState, Track};

const ARTIST_TRACK_IDS: SecondaryRowIds = SecondaryRowIds {
    row: "ar-tr",
    fav: "ar-tr-fav",
    queue: "ar-tr-q",
};

impl TimbreApp {
    pub(crate) fn render_artists_view(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total = self.state.catalog.artists.len();
        let count_str = (total > 0).then(|| {
            if total == 1 {
                "1 artist".to_owned()
            } else {
                format!("{} artists", format_count(total))
            }
        });
        let page_header = card_page_header("Artists", count_str, None, tokens);

        let left_list = self.render_artists_list(tokens, cx);
        let detail_stage = if let Some((detail, tracks)) = self.state.selected_artist.value() {
            self.render_artist_detail(detail, tracks, window, tokens, cx)
        } else {
            self.render_artist_pending_stage(tokens)
        };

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
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .child(left_list)
                    .child(detail_stage),
            )
    }

    fn render_artist_pending_stage(&self, tokens: &ThemeTokens) -> AnyElement {
        let phase = self.state.selected_artist.phase(Instant::now());
        if let Some(aid) = self.state.selected_artist.id()
            && let Some(artist) = self.state.catalog.artists.iter().find(|a| &a.id == aid)
        {
            let name = artist_display_name(&artist.name);
            let meta = format_album_count(usize::try_from(artist.album_count).unwrap_or(0));
            return div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(24.0))
                .pt(px(4.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(CONTENT_MAX_W_PX))
                        .flex()
                        .flex_col()
                        .gap(px(18.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(30.0))
                                        .line_height(px(34.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(tokens.ink_primary)
                                        .child_ellipsis(name),
                                )
                                .child(
                                    with_tnum(
                                        div().text_size(px(13.0)).text_color(tokens.ink_secondary),
                                    )
                                    .child(meta),
                                ),
                        )
                        .when(phase == LoadPhase::Slow, |col| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.ink_faint)
                                    .child("Loading artist..."),
                            )
                        }),
                )
                .into_any_element();
        }
        match phase {
            LoadPhase::Grace => div().flex_1().min_w(px(0.0)).h_full().into_any_element(),
            LoadPhase::Slow => empty_stage("Loading artist...", tokens),
            LoadPhase::Empty | LoadPhase::Ready => empty_stage("Select an artist", tokens),
        }
    }

    fn render_artists_list(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let artists = Arc::clone(&self.state.catalog.artists);
        let selected_id = self.state.selected_artist.id().cloned();
        let total = artists.len();
        let tok = *tokens;
        let scroll = self.artists_scroll.clone();
        let view = cx.entity().downgrade();

        let list = uniform_list("artists-uniform-list", total, move |range, _window, _cx| {
            range
                .filter_map(|idx| {
                    artists.get(idx).map(|artist| {
                        render_artist_row(idx, artist, selected_id.as_ref(), &tok, &view)
                    })
                })
                .collect()
        })
        .size_full()
        .track_scroll(scroll);

        div()
            .w(px(SPLIT_LIST_WIDTH_PX))
            .h_full()
            .flex_shrink_0()
            .pl(px(12.0))
            .pr(px(8.0))
            .pb(px(12.0))
            .overflow_hidden()
            .child(smooth_scroll_list(
                &self.artists_scroll,
                &self.smooth_scrolls.artists,
                self.state.reduce_motion,
                list,
            ))
            .into_any_element()
    }

    fn render_artist_detail(
        &self,
        detail: &ArtistDetail,
        tracks: &[Track],
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = self.render_artist_detail_header(detail, tracks, tokens, cx);
        let albums_row = self.render_artist_albums(&detail.albums.items, window, tokens, cx);
        let tracks_col = self.render_artist_tracks(tracks, tokens, cx);

        smooth_scroll_div(
            &self.artist_detail_scroll,
            &self.smooth_scrolls.artist_detail,
            self.state.reduce_motion,
            div()
                .id("artist-detail-scroll")
                .track_scroll(&self.artist_detail_scroll)
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .overflow_y_scroll()
                .px(px(24.0))
                .pt(px(4.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(CONTENT_MAX_W_PX))
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(24.0))
                        .child(header)
                        .when(!detail.albums.items.is_empty(), |col| {
                            col.child(titled_section("Albums", albums_row, 14.0, tokens))
                        })
                        .when(!tracks.is_empty(), |col| {
                            col.child(titled_section("Tracks", tracks_col, 8.0, tokens))
                        })
                        .child(div().h(px(24.0)).flex_shrink_0()),
                ),
        )
    }

    fn render_artist_albums(
        &self,
        albums: &[Album],
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let inner_w = content_card_inner_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let detail_inner_w = (inner_w - SPLIT_LIST_WIDTH_PX - CARD_INNER_PAD_X_PX).max(176.0);
        let cover_side = artist_album_grid_side(detail_inner_w);
        let view = cx.entity().downgrade();

        let mut albums_row = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            albums_row = albums_row.child(render_gallery_album_card(
                "ar-al",
                "ar-al-play",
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
        albums_row.into_any_element()
    }

    fn render_artist_tracks(
        &self,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut tracks_col = div().flex().flex_col().gap(px(2.0));
        for (idx, tr) in tracks.iter().enumerate() {
            tracks_col = tracks_col.child(render_secondary_track_row(
                self,
                ARTIST_TRACK_IDS,
                idx,
                tr,
                TrackListSource::ArtistTracks,
                tr.album.clone(),
                tokens,
                cx,
            ));
        }
        tracks_col.into_any_element()
    }
}

fn render_artist_row(
    idx: usize,
    artist: &Artist,
    selected_id: Option<&ArtistId>,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let active = selected_id == Some(&artist.id);
    let ar_id = artist.id.clone();
    let v_click = view.clone();
    let bg = if active {
        tokens.active_fill
    } else {
        gpui::transparent_black()
    };
    let label = artist_display_name(&artist.name);

    div()
        .id(("ar-row", idx))
        .w_full()
        .h(px(36.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(bg)
        .hover(|s| {
            s.bg(if active {
                tokens.active_fill
            } else {
                tokens.hover_fill
            })
        })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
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
                .text_size(px(13.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(tokens.ink_primary)
                .child_ellipsis(label),
        )
        .child(
            with_tnum(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint),
            )
            .child(format_count(
                usize::try_from(artist.album_count).unwrap_or(0),
            )),
        )
        .into_any_element()
}
