//! Responsive multi-column Cover Gallery for `Albums` (`176..232px` cards,
//! `24x28px` gaps, `8px` radius, two-line caption, and circular Play button).

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{NavSection, format_track_count};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, Rgba, SharedString, WeakEntity, Window, div,
    hsla, prelude::*, px, uniform_list,
};
use std::sync::Arc;
use timbre_client_kernel::{Album, PlaybackState, ThemeMode};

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
        albums: &[Album],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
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

        let albums = albums.to_vec();
        let row_count = albums.len().div_ceil(cols);
        let scroll = self.album_grid_scroll.clone();
        let view = cx.entity().downgrade();

        div().size_full().px(px(24.0)).pt(px(12.0)).child(
            uniform_list("albums-grid-rows", row_count, move |range, _window, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for row_idx in range {
                    let start = row_idx.saturating_mul(cols).min(albums.len());
                    let end = start.saturating_add(cols).min(albums.len());
                    let filled = end.saturating_sub(start);
                    let mut row_div = div()
                        .h(px(row_h))
                        .w_full()
                        .pb(px(gap_y))
                        .flex()
                        .items_start()
                        .gap(px(gap_x));
                    for item_idx in start..end {
                        let Some(album) = albums.get(item_idx) else {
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
                            item_idx,
                            &GalleryCardArgs {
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

pub(crate) fn render_gallery_album_card(
    prefix: &'static str,
    idx: usize,
    args: &GalleryCardArgs<'_>,
) -> AnyElement {
    let aid = args.album.id.clone();
    let v_click = args.view.clone();
    let group_name = SharedString::from(format!("{prefix}-grp-{idx}"));

    let sub = if args.album.display_artist.trim().is_empty() {
        format_track_count(usize::try_from(args.album.song_count).unwrap_or(0))
    } else {
        args.album.display_artist.clone()
    };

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
        div()
            .absolute()
            .inset_0()
            .rounded(px(8.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.18))
            .opacity(0.0)
            .group_hover(group_name.clone(), |s| s.opacity(1.0)),
    )
    .child(render_card_play_circle(
        prefix,
        idx,
        group_name.clone(),
        args,
    ));

    div()
        .id(SharedString::from(format!("{prefix}-{idx}")))
        .group(group_name)
        .w(px(args.cover_side))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_click.update(cx, |app, cx| {
                app.state.nav = NavSection::Albums;
                app.state.album_detail_open = true;
                app.state.grid_showing_detail = true;
                app.action_select_album(aid.clone(), cx);
                cx.notify();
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
    prefix: &'static str,
    idx: usize,
    group_name: SharedString,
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
        .id(SharedString::from(format!("{prefix}-play-{idx}")))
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
        .group_hover(group_name, |s| s.opacity(1.0))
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
