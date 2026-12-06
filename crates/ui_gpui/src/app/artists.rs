//! Borderless `260px` Artists list paired with transparent Artist Detail
//! inside the content card (`36px` rows, sentence-case headings, gallery cards).

use crate::app::TimbreApp;
use crate::app::album_tracks::render_secondary_track_row;
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::artists_header::artist_display_name;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_count;
use crate::app::surface::card_page_header;
use crate::app::widgets::{empty_stage, with_tnum};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, SharedString, WeakEntity, Window, div, prelude::*, px,
    uniform_list,
};
use timbre_client_kernel::{Album, Artist, ArtistDetail, ArtistId, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_artists_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let total = self.state.artists.len();
        let count_str = (total > 0).then(|| format_count(total));
        let page_header = card_page_header("Artists", count_str, None, &tokens);

        let left_list = self.render_artists_list(&tokens, cx);
        let detail_stage = match self.state.selected_artist.clone() {
            Some((detail, tracks)) => {
                self.render_artist_detail(&detail, &tracks, window, &tokens, cx)
            }
            None => empty_stage("Select an artist", &tokens),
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

    fn render_artists_list(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let artists = self.state.artists.clone();
        let selected_id = self.state.selected_artist_id.clone();
        let total = artists.len();
        let tok = *tokens;
        let scroll = self.artists_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .w(px(260.0))
            .h_full()
            .flex_shrink_0()
            .pl(px(12.0))
            .pr(px(8.0))
            .pb(px(12.0))
            .overflow_hidden()
            .child(
                uniform_list("artists-uniform-list", total, move |range, _window, _cx| {
                    range
                        .filter_map(|idx| {
                            artists.get(idx).map(|artist| {
                                render_artist_row(idx, artist, selected_id.as_ref(), &tok, &view)
                            })
                        })
                        .collect()
                })
                .size_full()
                .track_scroll(scroll),
            )
            .into_any_element()
    }

    fn render_artist_detail(
        &mut self,
        detail: &ArtistDetail,
        tracks: &[Track],
        window: &mut Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = self.render_artist_detail_header(detail, tracks, tokens, cx);
        let albums_row = self.render_artist_albums(&detail.albums.items, window, tokens, cx);
        let tracks_col = self.render_artist_tracks(tracks, tokens, cx);

        div()
            .id("artist-detail-scroll")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .px(px(24.0))
            .pt(px(4.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(24.0))
                    .child(header)
                    .when(!detail.albums.items.is_empty(), |col| {
                        col.child(artist_section("Albums", albums_row, 14.0, tokens))
                    })
                    .when(!tracks.is_empty(), |col| {
                        col.child(artist_section("Tracks", tracks_col, 8.0, tokens))
                    })
                    .child(div().h(px(24.0)).flex_shrink_0()),
            )
            .into_any_element()
    }

    fn render_artist_albums(
        &mut self,
        albums: &[Album],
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
        let detail_w = (vp_w - sidebar_w - drawer_w - 260.0 - 8.0 - 48.0).max(176.0);
        let cover_side = ((detail_w - 3.0 * 24.0) / 4.0).clamp(176.0, 212.0);
        let view = cx.entity().downgrade();

        let mut albums_row = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            albums_row = albums_row.child(render_gallery_album_card(
                "ar-al",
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
                "ar-tr",
                idx,
                tr,
                tracks,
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
        .id(SharedString::from(format!("ar-row-{idx}")))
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

fn artist_section(
    title: &'static str,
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
                .child(title),
        )
        .child(body)
        .into_any_element()
}
