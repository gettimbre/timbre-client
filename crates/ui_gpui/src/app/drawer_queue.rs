//! Right Drawer Queue panel with Round 5 `NOW PLAYING` + `UP NEXT` sections,
//! aligned timestamps, active `2x18` tick, and hover-only reorder/remove tools.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{active_row_tick, borderless_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, SharedString, WeakEntity, div, prelude::*, px,
    uniform_list,
};
use std::collections::HashMap;
use std::sync::Arc;
use timbre_client_kernel::{ArtId, PlaybackState, ThemeMode, TrackId};

#[derive(Clone)]
struct QueueRowData {
    q_idx: usize,
    title: String,
    subtitle: String,
    album_id: String,
    album_title: String,
    art_id: Option<ArtId>,
    dur_ms: u64,
}

impl TimbreApp {
    pub(crate) fn render_queue_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let theme = self.state.theme;
        let visible_ids = self.playback.queue().visible_tracks();
        let current_idx = self.playback.queue().current_index();
        let playing = self.state.playback_state == PlaybackState::Playing;

        if visible_ids.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Queue is empty"),
                )
                .into_any_element();
        }

        let rows = self.collect_queue_rows(&visible_ids);
        let span = (current_idx.map_or(0, |c| c + 1), rows.len());

        let (now_row, upcoming): (Option<QueueRowData>, Vec<QueueRowData>) = match current_idx {
            Some(cur) if cur < rows.len() => (
                rows.get(cur).cloned(),
                rows.get((cur + 1)..).unwrap_or(&[]).to_vec(),
            ),
            _ => (None, rows),
        };
        let now_art = now_row
            .as_ref()
            .and_then(|r| self.cover_image(r.art_id.as_ref(), false, cx));

        let upcoming_len = upcoming.len();
        let scroll = self.queue_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .size_full()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when_some(now_row, |col, active_row| {
                col.child(queue_section_heading("NOW PLAYING", &tokens))
                    .child(render_now_playing_card(
                        &active_row,
                        now_art,
                        playing,
                        theme,
                        &tokens,
                        &view,
                    ))
            })
            .child(queue_section_heading("UP NEXT", &tokens))
            .child(if upcoming_len == 0 {
                div()
                    .px(px(10.0))
                    .py(px(12.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .child("End of queue")
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(
                        uniform_list("queue-uniform-list", upcoming_len, move |range, _, cx| {
                            range
                                .filter_map(|idx| upcoming.get(idx))
                                .map(|row| {
                                    let art: Option<Arc<RenderImage>> = view
                                        .update(cx, |app, cx| {
                                            app.cover_image(row.art_id.as_ref(), false, cx)
                                        })
                                        .ok()
                                        .flatten();
                                    render_upcoming_row(row, art, span, theme, &tokens, &view)
                                })
                                .collect()
                        })
                        .size_full()
                        .track_scroll(scroll),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    fn collect_queue_rows(&self, visible_ids: &[TrackId]) -> Vec<QueueRowData> {
        let lookup: HashMap<TrackId, _> = self
            .state
            .queue_tracks
            .iter()
            .chain(self.state.tracks.iter())
            .map(|t| (t.id.clone(), t))
            .collect();
        visible_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| build_queue_row_data(idx, id, lookup.get(id).copied()))
            .collect()
    }
}

fn build_queue_row_data(
    idx: usize,
    id: &TrackId,
    track: Option<&timbre_client_kernel::Track>,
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

fn queue_section_heading(label: &'static str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .px(px(8.0))
        .pt(px(4.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_faint)
        .child(label)
        .into_any_element()
}

fn render_now_playing_card(
    row: &QueueRowData,
    art: Option<Arc<RenderImage>>,
    playing: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let q_idx = row.q_idx;
    let v_jump = view.clone();
    div()
        .id("q-now-playing")
        .relative()
        .w_full()
        .h(px(52.0))
        .px(px(10.0))
        .rounded(px(3.0))
        .bg(tokens.active_fill)
        .flex()
        .items_center()
        .gap(px(9.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_jump.update(cx, |app, cx| app.action_jump_queue(q_idx, cx));
        })
        .child(active_row_tick(52.0, true, tokens))
        .child(render_cover_box(
            art,
            &row.album_id,
            &row.album_title,
            34.0,
            2.0,
            false,
            theme,
            tokens,
        ))
        .child(queue_text_col(&row.title, &row.subtitle, true, tokens))
        .child(render_equalizer_bars(playing, tokens))
        .child(
            div()
                .flex_shrink_0()
                .w(px(38.0))
                .text_right()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .child(format_duration_ms(row.dur_ms)),
        )
        .into_any_element()
}

fn render_upcoming_row(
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
        .h(px(50.0))
        .px(px(10.0))
        .rounded(px(2.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(9.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_jump.update(cx, |app, cx| app.action_jump_queue(q_idx, cx));
        })
        .child(render_cover_box(
            art,
            &row.album_id,
            &row.album_title,
            34.0,
            2.0,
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
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_faint)
                        .group_hover(group_name, |s| s.opacity(0.0))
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
                .text_size(px(12.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    tokens.ink_primary
                } else {
                    tokens.ink_secondary
                })
                .child_ellipsis(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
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
