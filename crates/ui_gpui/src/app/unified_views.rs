//! Virtualized unified album grid and track list containers.

use crate::app::TimbreApp;
use crate::app::albums_grid::{GalleryCardArgs, render_gallery_album_card};
use crate::app::art_cache::ArtSize;
use crate::app::layout::{content_card_inner_width, fluid_album_grid};
use crate::app::state::unified::CatalogRow;
use crate::app::surface::SCROLL_END_PAD_PX;
use crate::app::tracks_row::{RemoteBadges, TrackRowCtx, render_track_list_row};
pub(crate) use crate::app::unified_rows::{
    remote_art_id, remote_badge_for, render_remote_album_card, render_remote_artist_list_row,
    render_remote_playlist_list_row, render_remote_track_catalog_row,
};
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, Window, div, prelude::*, uniform_list};
use std::sync::Arc;
use timbre_client_kernel::PlaybackState;
use timbre_client_kernel::model_federation::capability;

impl TimbreApp {
    #[expect(
        clippy::too_many_lines,
        reason = "virtualized unified album grid mixing local and remote cards"
    )]
    pub(crate) fn render_unified_album_grid(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tok = *tokens;
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let avail_w = content_card_inner_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let gap_x = 28.0_f32;
        let gap_y = 32.0_f32;
        let (cols, cover_side) = fluid_album_grid(avail_w, gap_x);
        let row_h = (cover_side + 46.0 + gap_y).ceil();

        let albums = Arc::clone(&self.state.catalog.unified.albums);
        let indices = Arc::clone(&self.state.catalog.unified.filtered_album_indices);
        let row_count = indices.len().div_ceil(cols);
        let view = cx.entity().downgrade();

        let list = uniform_list("albums-grid-rows", row_count, move |range, _window, cx| {
            let mut rows = Vec::with_capacity(range.len());
            for row_idx in range {
                let start = row_idx.saturating_mul(cols).min(indices.len());
                let end = start.saturating_add(cols).min(indices.len());
                let filled = end.saturating_sub(start);
                let mut row_div = div()
                    .h(px(row_h))
                    .w_full()
                    .pb(px(gap_y))
                    .flex()
                    .items_start()
                    .gap(px(gap_x));
                for item_idx in start..end {
                    let Some(raw_idx) =
                        indices.get(item_idx).and_then(|&i| usize::try_from(i).ok())
                    else {
                        continue;
                    };
                    let Some(entry) = albums.get(raw_idx) else {
                        continue;
                    };
                    match entry {
                        CatalogRow::Local(album) => {
                            let art = view
                                .update(cx, |app, cx| {
                                    app.cover_image(album.cover_art_id.as_ref(), ArtSize::Thumb, cx)
                                })
                                .ok()
                                .flatten();
                            let is_active_album = active_album_id.as_ref() == Some(&album.id);
                            row_div = row_div.child(render_gallery_album_card(
                                "al-card",
                                "al-card-play",
                                item_idx,
                                &GalleryCardArgs {
                                    album,
                                    art,
                                    cover_side,
                                    is_active_album,
                                    is_playing,
                                    theme,
                                    tokens: &tok,
                                    view: &view,
                                },
                            ));
                        }
                        CatalogRow::Remote(item) => {
                            let art_id = remote_art_id(item);
                            let (art, badge) = view
                                .update(cx, |app, cx| {
                                    (
                                        app.cover_image(art_id.as_ref(), ArtSize::Thumb, cx),
                                        remote_badge_for(app, item),
                                    )
                                })
                                .unwrap_or_default();
                            row_div = row_div.child(render_remote_album_card(
                                item_idx, item, art, cover_side, &badge, theme, &tok, &view,
                            ));
                        }
                    }
                }
                for _ in filled..cols {
                    row_div = row_div.child(div().w(px(cover_side)).flex_shrink_0());
                }
                rows.push(row_div);
            }
            rows
        })
        .size_full()
        .pb(px(SCROLL_END_PAD_PX - 32.0))
        .track_scroll(&self.album_grid_scroll);

        div()
            .size_full()
            .px(px(24.0))
            .pt(px(12.0))
            .child(smooth_scroll_list(
                &self.album_grid_scroll,
                &self.smooth_scrolls.albums,
                self.state.reduce_motion,
                list,
            ))
            .into_any_element()
    }

    pub(crate) fn render_unified_tracks_list(
        &self,
        total: usize,
        show_album: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let playback = self.state.playback.playback_state;
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let tok = *tokens;
        let view_list = cx.entity().downgrade();
        let tracks = Arc::clone(&self.state.catalog.unified.tracks);
        let indices = Arc::clone(&self.state.catalog.unified.filtered_track_indices);

        let list = uniform_list("all-tracks-list", total, move |range, _, cx| {
            let Some(app_entity) = view_list.upgrade() else {
                return Vec::new();
            };
            app_entity.update(cx, |app, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for display_idx in range {
                    let Some(raw_idx) = indices
                        .get(display_idx)
                        .and_then(|&i| usize::try_from(i).ok())
                    else {
                        continue;
                    };
                    let Some(entry) = tracks.get(raw_idx) else {
                        continue;
                    };
                    match entry {
                        CatalogRow::Local(track) => {
                            let art =
                                app.cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
                            let is_active = active_id.as_ref() == Some(&track.id);
                            let active_loaded = is_active
                                && (app.state.playback.engine_has_track
                                    || playback != PlaybackState::Stopped);
                            let is_fav = app.state.catalog.is_track_favorite(&track.id);
                            let badges = RemoteBadges {
                                provider: app.state.sources.provider_badge_label(&track.id),
                                unavailability: app
                                    .state
                                    .track_row_unavailability(&track.id, active_loaded),
                                is_preview: app.state.sources.is_preview_only(&track.id),
                            };
                            rows.push(render_track_list_row(
                                display_idx,
                                track,
                                art,
                                &TrackRowCtx {
                                    is_active,
                                    playback,
                                    show_album,
                                    is_fav,
                                    theme,
                                    badges,
                                },
                                &tok,
                                &view_list,
                            ));
                        }
                        CatalogRow::Remote(item) => {
                            let art_id = remote_art_id(item);
                            let art = app.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
                            let badge = remote_badge_for(app, item);
                            let can_station = app
                                .state
                                .sources
                                .provider_with(&item.id, capability::STATION)
                                .is_some();
                            rows.push(render_remote_track_catalog_row(
                                display_idx,
                                item,
                                art,
                                show_album,
                                active_id.as_ref().is_some_and(|id| id.as_str() == item.id),
                                &badge,
                                can_station,
                                theme,
                                &tok,
                                &view_list,
                            ));
                        }
                    }
                }
                rows
            })
        })
        .size_full()
        .pb(px(SCROLL_END_PAD_PX))
        .track_scroll(&self.tracks_scroll);

        smooth_scroll_list(
            &self.tracks_scroll,
            &self.smooth_scrolls.tracks,
            self.state.reduce_motion,
            list,
        )
    }
}
