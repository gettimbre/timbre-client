//! Responsive multi-column Cover Gallery for `Albums` (`176..232px` cards,
//! `24x28px` gaps, `8px` radius, two-line caption, and circular Play button)
//! backed by zero-clone `Arc<[Album]>` and `Arc<[u32]>` index slices.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::layout::content_card_inner_width;
use crate::app::state::format_track_count;
use crate::icons::{Icon, icon};
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Bounds, Context, FontWeight, Pixels, RenderImage, Rgba, WeakEntity, Window, canvas,
    div, hsla, prelude::*, px, uniform_list,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use timbre_client_kernel::{Album, PlaybackState, ThemeMode};

const CARD_GROUP: &str = "gallery-card-grp";

/// Inputs needed to render one cover-gallery album card across views.
pub(crate) struct GalleryCardArgs<'a> {
    pub(crate) album: &'a Album,
    pub(crate) art: Option<Arc<RenderImage>>,
    pub(crate) cover_side: f32,
    pub(crate) is_active_album: bool,
    pub(crate) is_playing: bool,
    pub(crate) theme: ThemeMode,
    pub(crate) tokens: &'a ThemeTokens,
    pub(crate) view: &'a WeakEntity<TimbreApp>,
}

impl TimbreApp {
    pub(crate) fn render_album_grid(
        &self,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
        let gap_x = 24.0_f32;
        let gap_y = 28.0_f32;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positive finite width ratio clamped to 1..=8 columns"
        )]
        let cols = (((avail_w + gap_x) / (176.0 + gap_x)).floor() as usize).clamp(1, 8);
        let cols_f = f32::from(u16::try_from(cols).unwrap_or(1)).max(1.0);
        let raw_side = ((avail_w - gap_x * (cols_f - 1.0)) / cols_f).floor();
        let cover_side = raw_side.clamp(176.0, 232.0).min(avail_w);
        let row_h = (cover_side + 46.0 + gap_y).ceil();

        let albums = Arc::clone(&self.state.catalog.albums);
        let indices = Arc::clone(&self.state.catalog.filtered_album_indices);
        let row_count = indices.len().div_ceil(cols);
        let scroll = self.album_grid_scroll.clone();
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
                    let Some(album) = albums.get(raw_idx) else {
                        continue;
                    };
                    let art: Option<Arc<RenderImage>> = view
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
                for _ in filled..cols {
                    row_div = row_div.child(div().w(px(cover_side)).flex_shrink_0());
                }
                rows.push(row_div);
            }
            rows
        })
        .size_full()
        .track_scroll(scroll);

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
    }
}

pub(crate) fn render_gallery_album_card(
    card_prefix: &'static str,
    play_prefix: &'static str,
    idx: usize,
    args: &GalleryCardArgs<'_>,
) -> AnyElement {
    let aid = args.album.id.clone();
    let v_click = args.view.clone();

    let sub = if args.album.display_artist.trim().is_empty() {
        format_track_count(usize::try_from(args.album.song_count).unwrap_or(0))
    } else {
        args.album.display_artist.clone()
    };

    let cover_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let probe_bounds = Rc::clone(&cover_bounds);
    let cover = render_cover_box(
        args.art.clone(),
        args.album.id.as_str(),
        &args.album.name,
        args.cover_side,
        8.0,
        false,
        args.theme,
        args.tokens,
    )
    .child(
        canvas(
            move |bounds, _, _| probe_bounds.set(Some(bounds)),
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0(),
    )
    .child(
        div()
            .absolute()
            .inset_0()
            .rounded(px(8.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.18))
            .opacity(0.0)
            .group_hover(CARD_GROUP, |s| s.opacity(1.0)),
    )
    .child(render_card_play_circle(play_prefix, idx, args));

    div()
        .id((card_prefix, idx))
        .group(CARD_GROUP)
        .w(px(args.cover_side))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            let src = cover_bounds.get();
            let _ = v_click.update(cx, |app, cx| {
                app.open_album_from(aid.clone(), src, 8.0, Some(window), cx);
            });
        })
        .child(cover)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(args.tokens.ink_primary)
                        .child_ellipsis(args.album.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(args.tokens.ink_secondary)
                        .child_ellipsis(sub),
                ),
        )
        .into_any_element()
}

fn render_card_play_circle(
    play_prefix: &'static str,
    idx: usize,
    args: &GalleryCardArgs<'_>,
) -> AnyElement {
    let album_id = args.album.id.clone();
    let is_active = args.is_active_album;
    let playing_here = is_active && args.is_playing;
    let view = args.view.clone();
    let icon_kind = if playing_here {
        Icon::Pause
    } else {
        Icon::Play
    };
    let dark_glyph: gpui::Hsla = Rgba {
        r: 14.0 / 255.0,
        g: 16.0 / 255.0,
        b: 21.0 / 255.0,
        a: 1.0,
    }
    .into();
    let (bg, icon_fg) = if is_active {
        (args.tokens.accent, args.tokens.on_accent)
    } else {
        let glyph = if args.theme == ThemeMode::Light {
            gpui::white()
        } else {
            dark_glyph
        };
        (args.tokens.ink_primary.opacity(0.92), glyph)
    };

    div()
        .id((play_prefix, idx))
        .absolute()
        .right(px(8.0))
        .bottom(px(8.0))
        .w(px(32.0))
        .h(px(32.0))
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .opacity(if is_active { 1.0 } else { 0.0 })
        .group_hover(CARD_GROUP, |s| s.opacity(1.0))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let _ = view.update(cx, |app, cx| {
                if is_active {
                    app.action_toggle_play(cx);
                } else {
                    app.action_play_album(album_id.clone(), cx);
                }
            });
        })
        .child(icon(icon_kind, 13.0, icon_fg))
        .into_any_element()
}
