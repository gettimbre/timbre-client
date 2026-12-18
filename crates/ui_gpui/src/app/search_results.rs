//! Memoized search matching and `Top result + Tracks + Albums` cards backed by
//! O(1) track index lookup and pre-folded album text.

use crate::app::TimbreApp;
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::layout::fluid_album_grid;
use crate::app::search_heart::SEARCH_ROW_GROUP;
use crate::app::state::{
    AppViewState, CachedSearch, SearchFilter, format_album_runtime, format_duration_ms,
    format_track_count, join_meta_parts,
};
use crate::app::widgets::{primary_icon_button, with_tnum};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Bounds, Context, FontWeight, Pixels, canvas, div, prelude::*};
use std::cell::Cell;
use std::rc::Rc;
use timbre_client_core::fold_text;
use timbre_client_kernel::{Album, PlaybackState, SearchEntry, Track};

/// Ensure `state.catalog.cached_search` holds up-to-date results for
/// `(trimmed, state.search_filter, state.catalog.library_epoch)`.
pub fn ensure_cached_search(state: &mut AppViewState, trimmed: &str) {
    let hit = state.catalog.cached_search.as_ref().is_some_and(|c| {
        c.library_epoch == state.catalog.library_epoch
            && c.filter == state.search_filter
            && c.query == trimmed
    });
    if hit {
        return;
    }
    let (hits, albums) = collect_search_matches(state, trimmed);
    state.catalog.cached_search = Some(CachedSearch {
        query: trimmed.to_owned(),
        filter: state.search_filter.clone(),
        library_epoch: state.catalog.library_epoch,
        hits,
        albums,
    });
}

/// Collect ranked track hits and matching album cards for `trimmed` under
/// `state.search_filter`.
pub fn collect_search_matches(
    state: &AppViewState,
    trimmed: &str,
) -> (Vec<SearchEntry>, Vec<Album>) {
    let filter = &state.search_filter;
    let folded_q = fold_text(trimmed);

    let mut hits: Vec<SearchEntry> = if trimmed.is_empty() {
        match filter {
            SearchFilter::Genre(genre) => state
                .catalog
                .tracks
                .iter()
                .filter(|t| t.genres.iter().any(|g| g.eq_ignore_ascii_case(genre)))
                .take(30)
                .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
                .collect(),
            SearchFilter::Albums => Vec::new(),
            _ => state
                .catalog
                .tracks
                .iter()
                .take(30)
                .map(|t| SearchEntry::new(t.id.clone(), &t.title, &t.display_artist, &t.album))
                .collect(),
        }
    } else if *filter == SearchFilter::Albums {
        Vec::new()
    } else {
        let search_limit = if matches!(filter, SearchFilter::Genre(_)) {
            state.catalog.tracks.len().max(200)
        } else {
            30
        };
        state
            .catalog
            .search_index
            .search(trimmed, search_limit)
            .into_iter()
            .map(|h| h.entry.clone())
            .collect()
    };

    if !trimmed.is_empty()
        && let SearchFilter::Genre(genre) = filter
    {
        hits.retain(|h| {
            state
                .catalog
                .track_by_id(&h.id)
                .is_some_and(|t| t.genres.iter().any(|g| g.eq_ignore_ascii_case(genre)))
        });
        hits.truncate(30);
    }

    let matching_albums: Vec<Album> = if *filter == SearchFilter::Tracks {
        Vec::new()
    } else {
        state
            .catalog
            .albums
            .iter()
            .zip(state.catalog.folded_albums.iter())
            .filter(|(al, (folded_name, folded_artist))| {
                let text_ok = trimmed.is_empty()
                    || folded_name.contains(&folded_q)
                    || folded_artist.contains(&folded_q);
                let genre_ok = match filter {
                    SearchFilter::Genre(g) => al.genres.iter().any(|x| x.eq_ignore_ascii_case(g)),
                    SearchFilter::Tracks => false,
                    _ => true,
                };
                text_ok && genre_ok
            })
            .take(16)
            .map(|(al, _)| al.clone())
            .collect()
    };

    (hits, matching_albums)
}

impl TimbreApp {
    pub(crate) fn render_search_top_album(
        &self,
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

        let cover_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let probe_bounds = Rc::clone(&cover_bounds);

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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_album_from(aid.clone(), cover_bounds.get(), 8.0, Some(window), cx);
            }))
            .child(
                render_cover_box(
                    art,
                    album.id.as_str(),
                    &album.name,
                    88.0,
                    8.0,
                    false,
                    theme,
                    tokens,
                )
                .child(
                    canvas(
                        move |bounds, _, _| probe_bounds.set(Some(bounds)),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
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
        &self,
        hits: &[SearchEntry],
        limit: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let mut track_rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, hit) in hits.iter().take(limit).enumerate() {
            let tid = hit.id.clone();
            let tr_meta = self.state.catalog.track_by_id(&hit.id);
            let alb_id = tr_meta.map_or(hit.album.as_str(), Track::art_seed);
            let art_id = tr_meta.and_then(|tr| tr.cover_art_id.as_ref());
            let dur_ms = tr_meta.map_or(0, |tr| tr.duration_ms);
            let art = self.cover_image(art_id, ArtSize::Mini, cx);
            let sub = join_meta_parts(&[&hit.artist, &hit.album]);
            let heart = self.render_search_heart(("srch-tr-fav", idx), &hit.id, true, tokens, cx);

            track_rows = track_rows.child(
                div()
                    .id(("srch-tr", idx))
                    .group(SEARCH_ROW_GROUP)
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
                        art, alb_id, &hit.album, 36.0, 5.0, false, theme, tokens,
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
                                    .child_ellipsis(hit.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink_secondary)
                                    .child_ellipsis(sub),
                            ),
                    )
                    .child(heart)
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
        &self,
        albums: &[Album],
        avail_w: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let cover_side = fluid_album_grid(avail_w, 24.0).1;
        let view = cx.entity().downgrade();

        let mut album_cards = div().flex().flex_wrap().gap(px(24.0));
        for (idx, al) in albums.iter().enumerate() {
            let art = self.cover_image(al.cover_art_id.as_ref(), ArtSize::Thumb, cx);
            let is_active = active_album_id.as_ref() == Some(&al.id);
            album_cards = album_cards.child(render_gallery_album_card(
                "srch-al",
                "srch-al-play",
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
        album_cards.into_any_element()
    }

    pub(crate) fn render_search_top_track(
        &self,
        top: &SearchEntry,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let tid = top.id.clone();
        let tr_meta = self.state.catalog.track_by_id(&top.id);
        let alb_id = tr_meta.map_or(top.album.as_str(), Track::art_seed);
        let art_id = tr_meta.and_then(|t| t.cover_art_id.as_ref());
        let dur_ms = tr_meta.map_or(0, |t| t.duration_ms);
        let art = self.cover_image(art_id, ArtSize::Thumb, cx);
        let dur_str = if dur_ms > 0 {
            format_duration_ms(dur_ms)
        } else {
            String::new()
        };
        let sub = join_meta_parts(&[&top.artist, &top.album, &dur_str]);
        let heart = self.render_search_heart("srch-top-fav", &top.id, false, tokens, cx);

        div()
            .p(px(18.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(render_cover_box(
                art, alb_id, &top.album, 78.0, 8.0, false, theme, tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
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
            .child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        primary_icon_button("srch-top-play", Icon::Play, "Play", tokens).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.action_play_track_id(tid.clone(), cx);
                            }),
                        ),
                    )
                    .child(heart),
            )
            .into_any_element()
    }
}
