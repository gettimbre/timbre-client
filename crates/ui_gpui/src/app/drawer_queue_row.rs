//! Queue drawer `52px` row builders with `40x40` mini covers, tabular
//! durations, zero-allocation tuple element IDs, and hover reorder/remove actions.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{QueueRowData, format_duration_ms};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{
    borderless_icon_button, render_equalizer_bars_colored, render_meta_chip, with_tnum,
};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, FontWeight, RenderImage, WeakEntity, div, hsla, prelude::*};
use std::sync::Arc;
use timbre_client_kernel::{ThemeMode, Track, TrackId, Unavailability};

const QUEUE_ROW_GROUP: &str = "q-row-grp";

pub(crate) fn build_queue_row_data(
    idx: usize,
    id: &TrackId,
    track: Option<&Track>,
) -> QueueRowData {
    match track {
        Some(tr) => QueueRowData {
            q_idx: idx,
            track_id: id.clone(),
            title: tr.title.clone(),
            subtitle: if tr.display_artist.trim().is_empty() {
                tr.album.clone()
            } else {
                tr.display_artist.clone()
            },
            album_id: tr.art_seed().to_owned(),
            album_title: tr.album.clone(),
            art_id: tr.cover_art_id.clone(),
            dur_ms: tr.duration_ms,
        },
        None => QueueRowData {
            q_idx: idx,
            track_id: id.clone(),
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
    provider_badge: Option<&str>,
    playing: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let v_expand = view.clone();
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
                .child(render_equalizer_bars_colored(
                    playing,
                    if theme == ThemeMode::Light {
                        gpui::white()
                    } else {
                        tokens.accent
                    },
                )),
        );

    div()
        .id("q-now-playing")
        .w_full()
        .h(px(56.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .bg(tokens.accent_soft_fill)
        .hover(|s| s.bg(tokens.active_fill))
        .flex()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            let _ = v_expand.update(cx, |app, cx| app.toggle_expand(Some(true), window, cx));
        })
        .child(cover)
        .child(queue_text_col(
            &row.title,
            &row.subtitle,
            true,
            provider_badge,
            None,
            tokens,
        ))
        .into_any_element()
}

pub(crate) struct UpcomingRowMeta<'a> {
    pub(crate) span: (usize, usize),
    pub(crate) provider_badge: Option<&'a str>,
    pub(crate) unavailability: Option<Unavailability>,
    pub(crate) theme: ThemeMode,
}

pub(crate) fn render_upcoming_row(
    row: &QueueRowData,
    art: Option<Arc<RenderImage>>,
    meta: &UpcomingRowMeta<'_>,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let q_idx = row.q_idx;
    let v_jump = view.clone();
    let controls = render_queue_row_controls(q_idx, meta.span, meta.theme, tokens, view);

    div()
        .id(("q-row", q_idx))
        .group(QUEUE_ROW_GROUP)
        .w_full()
        .h(px(52.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .when(meta.unavailability.is_some(), |el| el.opacity(0.55))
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
            meta.theme,
            tokens,
        ))
        .child(queue_text_col(
            &row.title,
            &row.subtitle,
            false,
            meta.provider_badge,
            meta.unavailability,
            tokens,
        ))
        .child(
            div()
                .w(px(86.0))
                .h(px(28.0))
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
                            .group_hover(QUEUE_ROW_GROUP, |s| s.opacity(0.0)),
                    )
                    .child(format_duration_ms(row.dur_ms)),
                )
                .child(controls),
        )
        .into_any_element()
}

fn queue_text_col(
    title: &str,
    subtitle: &str,
    active: bool,
    provider_badge: Option<&str>,
    unavailability: Option<Unavailability>,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_shrink_1()
                        .text_size(px(13.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            tokens.accent
                        } else {
                            tokens.ink_primary
                        })
                        .child_ellipsis(title.to_owned()),
                )
                .when_some(unavailability, |r, reason| {
                    r.child(render_meta_chip(reason.badge_label(), true, tokens))
                })
                .when(unavailability.is_none(), |r| {
                    r.when_some(provider_badge, |r, label| {
                        r.child(render_meta_chip(label.to_owned(), false, tokens))
                    })
                }),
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
    theme: ThemeMode,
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
        .group_hover(QUEUE_ROW_GROUP, |s| s.opacity(1.0))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(1.0))
        .when(q_idx > first_upcoming, |row| {
            row.child(
                borderless_icon_button(("q-up", q_idx), Icon::ChevronUp, 12.0, 28.0, false, tokens)
                    .tip("Move up", theme)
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
                    ("q-dn", q_idx),
                    Icon::ChevronDown,
                    12.0,
                    28.0,
                    false,
                    tokens,
                )
                .tip("Move down", theme)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_down.update(cx, |app, cx| {
                        app.action_move_queue(q_idx, q_idx + 1, cx);
                    });
                }),
            )
        })
        .child(
            borderless_icon_button(("q-rm", q_idx), Icon::Close, 12.0, 28.0, false, tokens)
                .tip("Remove from queue", theme)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_rm.update(cx, |app, cx| app.action_remove_queue_at(q_idx, cx));
                }),
        )
        .into_any_element()
}
