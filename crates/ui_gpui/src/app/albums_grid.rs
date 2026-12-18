//! Responsive multi-column Cover Gallery for `Albums` (`176..232px` cards,
//! `28x32px` gaps, `8px` radius, two-line caption, and circular Play button)
//! backed by zero-clone `Arc<[Album]>` and `Arc<[u32]>` index slices.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_track_count;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Bounds, FontWeight, Pixels, RenderImage, Rgba, WeakEntity, canvas, div, hsla,
    prelude::*,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use timbre_client_kernel::{Album, ThemeMode};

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
