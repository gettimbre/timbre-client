//! Virtualized `56px` Tracks row with `40x40` rounded cover art, hover Play
//! scrim, active accent equalizer, adaptive Title/Artist stack, and coral heart.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, flex_grow_weight, render_equalizer_bars,
    with_tnum,
};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, SharedString, WeakEntity, div, hsla, prelude::*,
    px,
};
use std::sync::Arc;
use timbre_client_kernel::{FavoriteKind, PlaybackState, ThemeMode, Track};

#[derive(Clone, Copy)]
pub(crate) struct TrackRowCtx {
    pub(crate) is_active: bool,
    pub(crate) playback: PlaybackState,
    pub(crate) show_album: bool,
    pub(crate) is_fav: bool,
    pub(crate) theme: ThemeMode,
}

pub(crate) fn render_track_list_row(
    idx: usize,
    track: &Track,
    art: Option<Arc<RenderImage>>,
    ctx: TrackRowCtx,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let v_play = view.clone();
    let group_name = SharedString::from(format!("trk-grp-{idx}"));
    let cover = render_row_cover(
        track,
        art,
        ctx.is_active,
        ctx.playback == PlaybackState::Playing,
        &group_name,
        ctx.theme,
        tokens,
    );
    let title_stack = render_title_stack(track, ctx.is_active, tokens);
    let actions =
        render_track_list_actions(idx, track, ctx.is_fav, group_name.clone(), tokens, view);

    let title_color_bg = if ctx.is_active {
        tokens.accent_soft_fill
    } else {
        gpui::transparent_black()
    };

    div()
        .id(SharedString::from(format!("trk-row-{idx}")))
        .group(group_name)
        .w_full()
        .h(px(56.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(title_color_bg)
        .hover(|s| {
            s.bg(if ctx.is_active {
                tokens.accent_soft_fill
            } else {
                tokens.hover_fill
            })
        })
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_play.update(cx, |app, cx| play_tracks_window(app, idx, cx));
        })
        .child(cover)
        .child(title_stack)
        .when(ctx.show_album, |row| {
            row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(13.0))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(track.album.clone()),
            )
        })
        .child(actions)
        .child(
            with_tnum(
                div()
                    .w(px(52.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_faint),
            )
            .child(format_duration_ms(track.duration_ms)),
        )
        .into_any_element()
}

fn render_row_cover(
    track: &Track,
    art: Option<Arc<RenderImage>>,
    is_active: bool,
    playing: bool,
    group_name: &SharedString,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> AnyElement {
    let base = render_cover_box(
        art,
        track.album_id.as_str(),
        &track.album,
        40.0,
        5.0,
        false,
        theme,
        tokens,
    );

    let overlay = if is_active {
        div()
            .absolute()
            .inset_0()
            .rounded(px(5.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.52))
            .flex()
            .items_center()
            .justify_center()
            .child(render_equalizer_bars(playing, tokens))
    } else {
        div()
            .absolute()
            .inset_0()
            .rounded(px(5.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.45))
            .opacity(0.0)
            .group_hover(group_name.clone(), |s| s.opacity(1.0))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Play, 14.0, gpui::white()))
    };

    div()
        .w(px(40.0))
        .h(px(40.0))
        .flex_shrink_0()
        .relative()
        .child(base)
        .child(overlay)
        .into_any_element()
}

fn render_title_stack(track: &Track, is_active: bool, tokens: &ThemeTokens) -> AnyElement {
    let artist = track.display_artist.trim();
    let album = track.album.trim();
    let subtitle = if !artist.is_empty() {
        Some(artist.to_owned())
    } else if !album.is_empty() {
        Some(album.to_owned())
    } else {
        None
    };

    let title_color = if is_active {
        tokens.accent
    } else {
        tokens.ink_primary
    };

    flex_grow_weight(div().min_w(px(0.0)), 1.6)
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(1.0))
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(title_color)
                .child_ellipsis(track.title.clone()),
        )
        .when_some(subtitle, |col, sub| {
            col.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .text_size(px(12.5))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(sub),
            )
        })
        .into_any_element()
}

fn render_track_list_actions(
    idx: usize,
    track: &Track,
    is_fav: bool,
    group_name: SharedString,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let tr_add = track.clone();
    let v_add = view.clone();
    let v_fav = view.clone();
    let tid = track.id.as_str().to_owned();

    let heart_btn = favorite_icon_button(
        SharedString::from(format!("trk-fav-{idx}")),
        is_fav,
        14.0,
        28.0,
        tokens,
    );
    let heart_el = if is_fav {
        heart_btn
    } else {
        heart_btn
            .opacity(0.0)
            .group_hover(group_name.clone(), |s| s.opacity(1.0))
    };

    div()
        .w(px(64.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(
            borderless_icon_button(
                SharedString::from(format!("trk-q-{idx}")),
                Icon::Plus,
                14.0,
                28.0,
                false,
                tokens,
            )
            .opacity(0.0)
            .group_hover(group_name, |s| s.opacity(1.0))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = v_add.update(cx, |app, cx| {
                    app.action_add_to_queue(tr_add.clone(), cx);
                });
            }),
        )
        .child(heart_el.on_click(move |_, _, cx| {
            cx.stop_propagation();
            let _ = v_fav.update(cx, |app, cx| {
                app.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
            });
        }))
        .into_any_element()
}

pub(crate) fn play_tracks_window(app: &mut TimbreApp, idx: usize, cx: &mut Context<TimbreApp>) {
    let len = app.state.tracks.len();
    let start = idx.saturating_sub(50);
    let end = start.saturating_add(500).min(len);
    let window = app
        .state
        .tracks
        .get(start..end)
        .map_or_default(<[Track]>::to_vec);
    let rel_idx = idx.saturating_sub(start);
    app.action_play_tracks(window, rel_idx, false, cx);
}
