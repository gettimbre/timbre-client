//! Responsive multi-column Cover Gallery for Lumina Stage `Albums` with
//! `10px` depth-framed covers, active album accent rim, and hover Play/Pause
//! squircle in the cover bottom-right.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{
    format_album_runtime, format_track_count, grid_column_count, grid_row_count, grid_row_slice,
    join_meta_parts,
};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, SharedString, WeakEntity, Window, div,
    prelude::*, px, uniform_list,
};
use std::sync::Arc;
use timbre_client_kernel::{Album, AlbumId, PlaybackState, ThemeMode};

struct AlbumCardCtx<'a> {
    album: &'a Album,
    art: Option<Arc<RenderImage>>,
    cover_side: f32,
    is_active_album: bool,
    is_playing: bool,
    theme: ThemeMode,
    tokens: &'a ThemeTokens,
    view: &'a WeakEntity<TimbreApp>,
}

impl TimbreApp {
    pub(crate) fn render_album_grid(
        &self,
        albums: &[Album],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let theme = self.state.theme;
        let active_album_id = self.playback.active_track().map(|t| t.album_id.clone());
        let is_playing = self.state.playback_state == PlaybackState::Playing;

        let vp_w = f32::from(window.viewport_size().width);
        let sidebar_w = if self.state.sidebar_open { 228.0 } else { 0.0 };
        let drawer_w = if self.state.right_drawer_open {
            316.0
        } else {
            0.0
        };
        let avail_w = (vp_w - sidebar_w - drawer_w - 56.0).max(220.0);
        let cols = grid_column_count(avail_w * 0.85).clamp(1, 5);
        let cols_f = f32::from(u16::try_from(cols).unwrap_or(1)).max(1.0);
        let gap = 22.0_f32;
        let cover_side = ((avail_w - gap * (cols_f - 1.0)) / cols_f)
            .floor()
            .clamp(136.0, 260.0);
        let row_h = (cover_side + 72.0).ceil();

        let albums = albums.to_vec();
        let row_count = grid_row_count(albums.len(), cols);
        let scroll = self.album_grid_scroll.clone();
        let view = cx.entity().downgrade();

        div().size_full().px(px(28.0)).pb(px(16.0)).child(
            uniform_list("albums-grid-rows", row_count, move |range, _window, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for row_idx in range {
                    let (start, end) = grid_row_slice(row_idx, cols, albums.len());
                    let filled = end.saturating_sub(start);
                    let mut row_div = div()
                        .h(px(row_h))
                        .w_full()
                        .pb(px(20.0))
                        .flex()
                        .items_start()
                        .gap(px(gap));
                    for item_idx in start..end {
                        let Some(album) = albums.get(item_idx) else {
                            continue;
                        };
                        let art: Option<Arc<RenderImage>> = view
                            .update(cx, |app, cx| {
                                app.cover_image(album.cover_art_id.as_ref(), false, cx)
                            })
                            .ok()
                            .flatten();
                        let is_active_album = active_album_id.as_ref() == Some(&album.id);
                        row_div = row_div.child(render_album_card(
                            item_idx,
                            &AlbumCardCtx {
                                album,
                                art,
                                cover_side,
                                is_active_album,
                                is_playing,
                                theme,
                                tokens: &tokens,
                                view: &view,
                            },
                        ));
                    }
                    for _ in filled..cols {
                        row_div = row_div.child(div().w(px(cover_side)).flex_shrink_0());
                    }
                    rows.push(row_div);
                }
                rows
            })
            .size_full()
            .track_scroll(scroll),
        )
    }
}

fn render_album_card(idx: usize, ctx: &AlbumCardCtx<'_>) -> AnyElement {
    let aid = ctx.album.id.clone();
    let aid_play = ctx.album.id.clone();
    let v_click = ctx.view.clone();
    let v_play = ctx.view.clone();
    let group_name = SharedString::from(format!("al-card-grp-{idx}"));
    let playing_here = ctx.is_active_album && ctx.is_playing;

    let year_str = ctx.album.year.map_or_default(|y| y.to_string());
    let sub = if ctx.album.display_artist.trim().is_empty() {
        format_track_count(usize::try_from(ctx.album.song_count).unwrap_or(0))
    } else {
        join_meta_parts(&[&ctx.album.display_artist, &year_str])
    };
    let right_meta = format_album_runtime(ctx.album.duration_ms);
    let is_active_album = ctx.is_active_album;

    let mut cover = render_cover_box(
        ctx.art.clone(),
        ctx.album.id.as_str(),
        &ctx.album.name,
        ctx.cover_side,
        10.0,
        false,
        ctx.theme,
        ctx.tokens,
    );
    if is_active_album {
        cover = cover.border_color(ctx.tokens.accent.opacity(0.65));
    }
    cover = cover.child(render_card_play_squircle(
        idx,
        aid_play,
        is_active_album,
        playing_here,
        group_name.clone(),
        ctx.tokens,
        v_play,
    ));

    div()
        .id(SharedString::from(format!("al-card-{idx}")))
        .group(group_name)
        .w(px(ctx.cover_side))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(9.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_click.update(cx, |app, cx| {
                app.state.album_detail_open = true;
                app.state.grid_showing_detail = true;
                app.action_select_album(aid.clone(), cx);
                cx.notify();
            });
        })
        .child(cover)
        .child(
            div()
                .px(px(2.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ctx.tokens.ink_primary)
                        .child_ellipsis(ctx.album.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(12.0))
                                .text_color(ctx.tokens.ink_secondary)
                                .child_ellipsis(sub),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .text_color(ctx.tokens.ink_faint)
                                .child(right_meta),
                        ),
                ),
        )
        .into_any_element()
}

fn render_card_play_squircle(
    idx: usize,
    album_id: AlbumId,
    is_active_album: bool,
    playing_here: bool,
    group_name: SharedString,
    tokens: &ThemeTokens,
    view: WeakEntity<TimbreApp>,
) -> AnyElement {
    let icon_kind = if playing_here {
        Icon::Pause
    } else {
        Icon::Play
    };
    let icon_fg = if is_active_album {
        tokens.on_accent
    } else {
        tokens.ink_primary
    };

    let btn = div()
        .id(SharedString::from(format!("al-card-play-{idx}")))
        .absolute()
        .right(px(10.0))
        .bottom(px(10.0))
        .w(px(36.0))
        .h(px(36.0))
        .rounded(px(9.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .opacity(if is_active_album { 1.0 } else { 0.0 })
        .group_hover(group_name, |s| s.opacity(1.0))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let _ = view.update(cx, |app, cx| {
                if is_active_album {
                    app.action_toggle_play(cx);
                } else {
                    app.action_play_album(album_id.clone(), cx);
                }
            });
        })
        .child(icon(icon_kind, 14.0, icon_fg));

    if is_active_album {
        btn.bg(tokens.cta_background()).into_any_element()
    } else {
        btn.border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_popover.opacity(0.84))
            .into_any_element()
    }
}
