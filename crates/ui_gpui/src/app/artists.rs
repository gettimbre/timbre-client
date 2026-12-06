//! Virtualized Artists rail paired with transparent Artist Detail
//! (albums + tracks) following the Lumina Stage glass palette.

use crate::app::TimbreApp;
use crate::app::album_tracks::render_secondary_track_row;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{NavSection, format_album_runtime, format_track_count};
use crate::app::widgets::{empty_stage, primary_icon_button};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, SharedString, WeakEntity, div, prelude::*, px, uniform_list,
};
use timbre_client_kernel::{Album, Artist, ArtistDetail, ArtistId, Track};

impl TimbreApp {
    pub(crate) fn render_artists_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let left_list = self.render_artists_list(&tokens, cx);
        let detail_stage = match self.state.selected_artist.clone() {
            Some((detail, tracks)) => self.render_artist_detail(&detail, &tracks, &tokens, cx),
            None => empty_stage("Select an artist", &tokens),
        };
        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .child(left_list)
            .child(detail_stage)
    }

    fn render_artists_list(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let artists = self.state.artists.clone();
        let selected_id = self.state.selected_artist_id.clone();
        let total = artists.len();
        let tok = *tokens;
        let scroll = self.artists_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .h_full()
            .py(px(8.0))
            .pl(px(18.0))
            .flex_shrink_0()
            .child(
                div()
                    .w(px(274.0))
                    .h_full()
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_subtle)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .px(px(16.0))
                            .pt(px(12.0))
                            .pb(px(8.0))
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_faint)
                                    .child("ALL ARTISTS"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.ink_faint)
                                    .child(format!("{total}")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .px(px(8.0))
                            .pb(px(8.0))
                            .overflow_hidden()
                            .child(
                                uniform_list(
                                    "artists-uniform-list",
                                    total,
                                    move |range, _window, _cx| {
                                        range
                                            .filter_map(|idx| {
                                                artists.get(idx).map(|artist| {
                                                    render_artist_row(
                                                        idx,
                                                        artist,
                                                        selected_id.as_ref(),
                                                        &tok,
                                                        &view,
                                                    )
                                                })
                                            })
                                            .collect()
                                    },
                                )
                                .size_full()
                                .track_scroll(scroll),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_artist_detail(
        &mut self,
        detail: &ArtistDetail,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = render_artist_detail_header(&detail.artist.name, tracks, tokens, cx);
        let albums_row = self.render_artist_albums(&detail.albums.items, tokens, cx);
        let tracks_col = self.render_artist_tracks(tracks, tokens, cx);

        div()
            .id("artist-detail-scroll")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .px(px(28.0))
            .py(px(16.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(header)
                    .child(artist_section("ALBUMS", albums_row, 10.0, tokens))
                    .child(artist_section("TRACKS", tracks_col, 8.0, tokens)),
            )
            .into_any_element()
    }

    fn render_artist_albums(
        &mut self,
        albums: &[Album],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let mut albums_row = div().flex().flex_wrap().gap(px(14.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), false, cx);
            let aid = al.id.clone();
            let sub = format!(
                "{}  \u{00b7}  {}",
                format_track_count(usize::try_from(al.song_count).unwrap_or(0)),
                format_album_runtime(al.duration_ms)
            );
            albums_row = albums_row.child(
                div()
                    .id(SharedString::from(format!("ar-al-{idx}")))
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
                            .text_size(px(11.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            );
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
        tokens.accent_soft_fill
    } else {
        gpui::transparent_black()
    };
    let label = artist_display_name(&artist.name);

    div()
        .id(SharedString::from(format!("ar-row-{idx}")))
        .w_full()
        .h(px(40.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(bg)
        .hover(|s| {
            s.bg(if active {
                tokens.accent_soft_fill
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
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(tokens.ink_primary)
                .child_ellipsis(label),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .child(format!("{} al", artist.album_count)),
        )
        .into_any_element()
}

fn render_artist_detail_header(
    raw_name: &str,
    tracks: &[Track],
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let play_all = tracks.to_vec();
    let artist_title = artist_display_name(raw_name);
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(tokens.line)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_secondary)
                        .child("ARTIST"),
                )
                .child(
                    div()
                        .text_size(px(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(artist_title),
                ),
        )
        .when(!play_all.is_empty(), |row| {
            row.child(
                primary_icon_button("ar-play-all", Icon::Play, "Play Artist", tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_play_tracks(play_all.clone(), 0, false, cx);
                    }),
                ),
            )
        })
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
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_faint)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

fn artist_display_name(raw: &str) -> String {
    if raw.trim().is_empty() {
        "Unknown Artist".to_owned()
    } else {
        raw.to_owned()
    }
}
