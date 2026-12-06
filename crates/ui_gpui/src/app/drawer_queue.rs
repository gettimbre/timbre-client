//! Right Queue panel with sentence-case `"Now playing"` and `"Up next"`
//! headings, centered empty state, and `52px` rows with `40x40` mini covers.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::drawer_queue_row::{
    QueueRowData, build_queue_row_data, render_now_playing_card, render_upcoming_row,
};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, RenderImage, div, prelude::*, px, uniform_list};
use std::collections::HashMap;
use std::sync::Arc;
use timbre_client_kernel::{PlaybackState, TrackId};

impl TimbreApp {
    pub(crate) fn render_queue_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let theme = self.state.theme;
        let visible_ids = self.playback.queue().visible_tracks();
        let current_idx = self.playback.queue().current_index();
        let playing = self.state.playback_state == PlaybackState::Playing;

        if visible_ids.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .p(px(20.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_secondary)
                        .text_center()
                        .child("Queue is empty"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_faint)
                        .text_center()
                        .child("Play an album or add songs with +"),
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
            .and_then(|r| self.cover_image(r.art_id.as_ref(), ArtSize::Mini, cx));

        let upcoming_len = upcoming.len();
        let scroll = self.queue_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .size_full()
            .px(px(6.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .when_some(now_row, |col, active_row| {
                col.child(queue_section_heading("Now playing", &tokens))
                    .child(render_now_playing_card(
                        &active_row,
                        now_art,
                        playing,
                        theme,
                        &tokens,
                        &view,
                    ))
            })
            .child(queue_section_heading("Up next", &tokens))
            .child(if upcoming_len == 0 {
                div()
                    .px(px(10.0))
                    .py(px(12.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child("Nothing else queued")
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
                                            app.cover_image(row.art_id.as_ref(), ArtSize::Mini, cx)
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

fn queue_section_heading(label: &'static str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .px(px(10.0))
        .pt(px(6.0))
        .pb(px(2.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_secondary)
        .child(label)
        .into_any_element()
}
