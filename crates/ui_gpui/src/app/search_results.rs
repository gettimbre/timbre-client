//! Search result filtering and `Top result + Tracks + Albums` cards.

use crate::app::TimbreApp;
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{
    AppViewState, NavSection, SearchFilter, format_album_runtime, format_duration_ms,
    format_track_count, join_meta_parts,
};
use crate::app::widgets::{primary_icon_button, with_tnum};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use std::collections::HashSet;
use timbre_client_core::fold_text;
use timbre_client_kernel::{Album, PlaybackState, SearchEntry, TrackId};

pub(crate) fn collect_search_matches(
    state: &AppViewState,
    trimmed: &str,
) -> (Vec<SearchEntry>, Vec<Album>) {
    let filter = &state.search_filter;
    let folded_q = fold_text(trimmed);

    let mut hits: Vec<SearchEntry> = if trimmed.is_empty() {
        match filter {
            SearchFilter::Genre(genre) => state
                .tracks
                .iter()
                .filter(|t| t.genres.iter().any(|g| g.eq_ignore_ascii_case(genre)))
                .take(30)
                .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
                .collect(),
            SearchFilter::Albums => Vec::new(),
            _ => state
                .tracks
                .iter()
                .take(30)
                .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
                .collect(),
        }
    } else if *filter == SearchFilter::Albums {
        Vec::new()
    } else {
        state
            .search_index
            .search(trimmed, 30)
            .into_iter()
            .map(|h| h.entry.clone())
            .collect()
    };

    if !trimmed.is_empty()
        && let SearchFilter::Genre(genre) = filter
    {
        let hit_ids: HashSet<&TrackId> = hits.iter().map(|h| &h.id).collect();
        let matching_ids: HashSet<&TrackId> = state
            .tracks
            .iter()
            .filter(|t| {
                hit_ids.contains(&t.id) && t.genres.iter().any(|g| g.eq_ignore_ascii_case(genre))
            })
            .map(|t| &t.id)
            .collect();
        hits.retain(|h| matching_ids.contains(&h.id));
    }

    let mut matching_albums: Vec<Album> = state
        .albums
        .iter()
        .filter(|al| {
            let text_ok = trimmed.is_empty()
                || fold_text(&al.name).contains(&folded_q)
                || fold_text(&al.display_artist).contains(&folded_q);
            let genre_ok = match filter {
                SearchFilter::Genre(g) => al.genres.iter().any(|x| x.eq_ignore_ascii_case(g)),
                SearchFilter::Tracks => false,
                _ => true,
            };
            text_ok && genre_ok
        })
        .take(8)
        .cloned()
        .collect();
    if *filter == SearchFilter::Tracks {
        matching_albums.clear();
    }

    (hits, matching_albums)
}

impl TimbreApp {
    pub(crate) fn render_search_top_album(
        &mut self,
        album: &Album,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let art = self.cover_image(album.cover_art_id.as_ref(), ArtSize::Thumb, cx);
        let aid = album.id.clone();
        let year_str = album.year.map_or_default(|y| y.to_string());
        let tr_str = format_track_count(usize::try_from(album.song_count).unwrap_or(0));
        let runtime_str = format_album_runtime(album.duration_ms);
        let sub = join_meta_parts(&[&album.display_artist, &year_str, &tr_str, &runtime_str]);

        div()
            .id("srch-top-album")
            .p(px(18.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .hover(|s| s.bg(tokens.active_fill))
            .flex()
            .flex_col()
            .gap(px(12.0))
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
                album.id.as_str(),
                &album.name,
                88.0,
                8.0,
                false,
                theme,
                tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(album.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_search_tracks(
        &mut self,
        hits: &[SearchEntry],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let entries: Vec<_> = hits
            .iter()
            .take(5)
            .map(|hit| {
                let meta = self
                    .state
                    .tracks
                    .iter()
                    .find(|tr| tr.id == hit.id)
                    .map(|tr| {
                        (
                            tr.album_id.as_str().to_owned(),
                            tr.cover_art_id.clone(),
                            tr.duration_ms,
                        )
                    });
                (hit.clone(), meta)
            })
            .collect();

        let mut track_rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, (hit, meta)) in entries.into_iter().enumerate() {
            let tid = hit.id.clone();
            let (alb_id, art_id, dur_ms) = meta.unwrap_or_else(|| (hit.album.clone(), None, 0));
            let art = self.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
            let sub = join_meta_parts(&[&hit.artist, &hit.album]);

            track_rows = track_rows.child(
                div()
                    .id(SharedString::from(format!("srch-tr-{idx}")))
                    .w_full()
                    .h(px(48.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .hover(|s| s.bg(tokens.hover_fill))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_play_track_id(tid.clone(), cx);
                    }))
                    .child(render_cover_box(
                        art, &alb_id, &hit.album, 36.0, 5.0, false, theme, tokens,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.ink_primary)
                                    .child_ellipsis(hit.title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink_secondary)
                                    .child_ellipsis(sub),
                            ),
                    )
                    .when(dur_ms > 0, |r| {
                        r.child(
                            with_tnum(div().flex_shrink_0().text_xs().text_color(tokens.ink_faint))
                                .child(format_duration_ms(dur_ms)),
                        )
                    }),
            );
        }
        track_rows.into_any_element()
    }

    pub(crate) fn render_search_albums(
        &mut self,
        albums: &[Album],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback_state == PlaybackState::Playing;
        let view = cx.entity().downgrade();

        let mut album_cards = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            album_cards = album_cards.child(render_gallery_album_card(
                "srch-al",
                idx,
                &GalleryCardArgs {
                    album: al,
                    art,
                    cover_side: 176.0,
                    is_active_album: is_active,
                    is_playing,
                    theme,
                    tokens,
                    view: &view,
                },
            ));
        }
        album_cards.into_any_element()
    }

    pub(crate) fn render_search_top_track(
        &mut self,
        top: &SearchEntry,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let tid = top.id.clone();
        let matched_track = self.state.tracks.iter().find(|t| t.id == top.id).cloned();
        let (alb_id, art_id, dur_ms) = matched_track.as_ref().map_or_else(
            || (top.album.clone(), None, 0),
            |t| {
                (
                    t.album_id.as_str().to_owned(),
                    t.cover_art_id.clone(),
                    t.duration_ms,
                )
            },
        );
        let art = self.cover_image(art_id.as_ref(), ArtSize::Thumb, cx);
        let dur_str = if dur_ms > 0 {
            format_duration_ms(dur_ms)
        } else {
            String::new()
        };
        let sub = join_meta_parts(&[&top.artist, &top.album, &dur_str]);

        div()
            .p(px(18.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(render_cover_box(
                art, &alb_id, &top.album, 78.0, 8.0, false, theme, tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(top.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            )
            .child(div().pt(px(2.0)).child(
                primary_icon_button("srch-top-play", Icon::Play, "Play", tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_play_track_id(tid.clone(), cx);
                    }),
                ),
            ))
            .into_any_element()
    }
}
