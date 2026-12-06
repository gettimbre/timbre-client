//! Queue drawer `52px` row builders with `40x40` mini covers, tabular
//! durations, and hover reorder/remove actions.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{borderless_icon_button, render_equalizer_bars, with_tnum};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, FontWeight, RenderImage, SharedString, WeakEntity, div, hsla, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::{ArtId, ThemeMode, Track, TrackId};

#[derive(Clone)]
pub(crate) struct QueueRowData {
    pub(crate) q_idx: usize,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) album_id: String,
    pub(crate) album_title: String,
    pub(crate) art_id: Option<ArtId>,
    pub(crate) dur_ms: u64,
}

pub(crate) fn build_queue_row_data(
    idx: usize,
    id: &TrackId,
    track: Option<&Track>,
) -> QueueRowData {
    match track {
        Some(tr) => QueueRowData {
            q_idx: idx,
            title: tr.title.clone(),
            subtitle: if tr.display_artist.trim().is_empty() {
                tr.album.clone()
            } else {
                tr.display_artist.clone()
            },
            album_id: tr.album_id.as_str().to_owned(),
            album_title: tr.album.clone(),
            art_id: tr.cover_art_id.clone(),
            dur_ms: tr.duration_ms,
        },
        None => QueueRowData {
            q_idx: idx,
            title: id.as_str().to_owned(),
            subtitle: String::new(),
            album_id: "none".to_owned(),
            album_title: id.as_str().to_owned(),
            art_id: None,
            dur_ms: 0,
        },
    }
}

pub(crate) fn render_now_playing_card(
    row: &QueueRowData,
    art: Option<Arc<RenderImage>>,
    playing: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let q_idx = row.q_idx;
    let v_jump = view.clone();
    let cover = div()
        .w(px(40.0))
        .h(px(40.0))
        .flex_shrink_0()
        .relative()
        .child(render_cover_box(
            art,
            &row.album_id,
            &row.album_title,
            40.0,
            5.0,
            false,
            theme,
            tokens,
        ))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(5.0))
                .bg(hsla(0.0, 0.0, 0.0, 0.52))
                .flex()
                .items_center()
                .justify_center()
                .child(render_equalizer_bars(playing, tokens)),
        );

    div()
        .id("q-now-playing")
        .w_full()
        .h(px(56.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .bg(tokens.accent_soft_fill)
        .flex()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_jump.update(cx, |app, cx| app.action_jump_queue(q_idx, cx));
        })
        .child(cover)
        .child(queue_text_col(&row.title, &row.subtitle, true, tokens))
        .child(
            with_tnum(
                div()
                    .flex_shrink_0()
                    .w(px(38.0))
                    .text_right()
                    .text_size(px(11.5))
                    .text_color(tokens.ink_faint),
            )
            .child(format_duration_ms(row.dur_ms)),
        )
        .into_any_element()
}

pub(crate) fn render_upcoming_row(
    row: &QueueRowData,
    art: Option<Arc<RenderImage>>,
    span: (usize, usize),
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let q_idx = row.q_idx;
    let v_jump = view.clone();
    let group_name = SharedString::from(format!("q-grp-{q_idx}"));
    let controls = render_queue_row_controls(q_idx, span, group_name.clone(), tokens, view);

    div()
        .id(SharedString::from(format!("q-row-{q_idx}")))
        .group(group_name.clone())
        .w_full()
        .h(px(52.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_jump.update(cx, |app, cx| app.action_jump_queue(q_idx, cx));
        })
        .child(render_cover_box(
            art,
            &row.album_id,
            &row.album_title,
            40.0,
            5.0,
            false,
            theme,
            tokens,
        ))
        .child(queue_text_col(&row.title, &row.subtitle, false, tokens))
        .child(
            div()
                .w(px(62.0))
                .h(px(26.0))
                .flex_shrink_0()
                .relative()
                .flex()
                .items_center()
                .justify_end()
                .child(
                    with_tnum(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.ink_faint)
                            .group_hover(group_name, |s| s.opacity(0.0)),
                    )
                    .child(format_duration_ms(row.dur_ms)),
                )
                .child(controls),
        )
        .into_any_element()
}

fn queue_text_col(title: &str, subtitle: &str, active: bool, tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active {
                    tokens.accent
                } else {
                    tokens.ink_primary
                })
                .child_ellipsis(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.ink_secondary)
                .child_ellipsis(subtitle.to_owned()),
        )
        .into_any_element()
}

fn render_queue_row_controls(
    q_idx: usize,
    span: (usize, usize),
    group_name: SharedString,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let v_up = view.clone();
    let v_down = view.clone();
    let v_rm = view.clone();
    let (first_upcoming, total) = span;

    div()
        .absolute()
        .inset_0()
        .opacity(0.0)
        .group_hover(group_name, |s| s.opacity(1.0))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(1.0))
        .when(q_idx > first_upcoming, |row| {
            row.child(
                borderless_icon_button(
                    SharedString::from(format!("q-up-{q_idx}")),
                    Icon::ChevronUp,
                    12.0,
                    20.0,
                    false,
                    tokens,
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_up.update(cx, |app, cx| {
                        app.action_move_queue(q_idx, q_idx - 1, cx);
                    });
                }),
            )
        })
        .when(q_idx + 1 < total, |row| {
            row.child(
                borderless_icon_button(
                    SharedString::from(format!("q-dn-{q_idx}")),
                    Icon::ChevronDown,
                    12.0,
                    20.0,
                    false,
                    tokens,
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_down.update(cx, |app, cx| {
                        app.action_move_queue(q_idx, q_idx + 1, cx);
                    });
                }),
            )
        })
        .child(
            borderless_icon_button(
                SharedString::from(format!("q-rm-{q_idx}")),
                Icon::Close,
                11.0,
                20.0,
                false,
                tokens,
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = v_rm.update(cx, |app, cx| app.action_remove_queue_at(q_idx, cx));
            }),
        )
        .into_any_element()
}
