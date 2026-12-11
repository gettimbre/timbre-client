//! Right Queue panel backed by `CachedQueueRows` keyed on `(queue_generation,
//! library_epoch)` so rendering performs zero track-id clones or map rebuilds.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::drawer_queue_row::{
    UpcomingRowMeta, build_queue_row_data, render_now_playing_card, render_upcoming_row,
};
use crate::app::state::{CachedQueueRows, QueueRowData};
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, uniform_list};
use std::collections::HashMap;
use std::sync::Arc;
use timbre_client_kernel::{PlaybackState, Track, TrackId};

impl TimbreApp {
    pub(crate) fn render_queue_panel(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tok = *tokens;
        let theme = self.state.theme;
        if self.playback.queue().is_empty() {
            return render_empty_queue_panel(tokens);
        }

        let station_card = self.render_station_card(tokens, cx);
        let rows = self.ensure_cached_queue_rows();
        let current_idx = self.playback.queue().current_index();
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let total = rows.len();
        let (now_idx, upcoming_start) = match current_idx {
            Some(cur) if cur < total => (Some(cur), cur + 1),
            _ => (None, 0),
        };
        let span = (upcoming_start, total);
        let now_row = now_idx.and_then(|cur| rows.get(cur));
        let now_art = now_row.and_then(|r| self.cover_image(r.art_id.as_ref(), ArtSize::Mini, cx));
        let upcoming_len = total.saturating_sub(upcoming_start);

        let scroll = self.queue_scroll.clone();
        let view = cx.entity().downgrade();
        let list_rows = Arc::clone(&rows);

        div()
            .size_full()
            .px(px(6.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .when_some(station_card, |col, card| {
                col.child(div().pt(px(4.0)).child(card))
            })
            .when_some(now_row, |col, active_row| {
                col.child(queue_section_heading("Now playing", tokens))
                    .child(render_now_playing_card(
                        active_row, now_art, playing, theme, tokens, &view,
                    ))
            })
            .child(queue_section_heading("Up next", tokens))
            .child(if upcoming_len == 0 {
                div()
                    .px(px(10.0))
                    .py(px(12.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child("Nothing else queued")
                    .into_any_element()
            } else {
                let list = uniform_list("queue-uniform-list", upcoming_len, move |range, _, cx| {
                    range
                        .filter_map(|rel| list_rows.get(upcoming_start + rel))
                        .map(|row| {
                            let (art, badge, unavail) = view
                                .update(cx, |app, cx| {
                                    (
                                        app.cover_image(row.art_id.as_ref(), ArtSize::Mini, cx),
                                        app.state.sources.provider_badge_label(&row.track_id),
                                        app.state.sources.track_availability(&row.track_id),
                                    )
                                })
                                .unwrap_or((None, None, None));
                            let meta = UpcomingRowMeta {
                                span,
                                provider_badge: badge.as_deref(),
                                unavailability: unavail,
                                theme,
                            };
                            render_upcoming_row(row, art, &meta, &tok, &view)
                        })
                        .collect()
                })
                .size_full()
                .track_scroll(scroll);

                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(smooth_scroll_list(
                        &self.queue_scroll,
                        &self.smooth_scrolls.queue,
                        self.state.reduce_motion,
                        list,
                    ))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn ensure_cached_queue_rows(&mut self) -> Arc<[QueueRowData]> {
        let queue_gen = self.playback.queue().generation_id();
        let lib_epoch = self.state.catalog.library_epoch;
        if let Some(cached) = self.state.catalog.cached_queue_rows.as_ref()
            && cached.queue_generation == queue_gen
            && cached.library_epoch == lib_epoch
        {
            return Arc::clone(&cached.rows);
        }
        let visible_ids = self.playback.queue().visible_tracks();
        let queue_lookup: HashMap<&TrackId, &Track> = self
            .state
            .catalog
            .queue_tracks
            .iter()
            .map(|t| (&t.id, t))
            .collect();
        let built: Vec<QueueRowData> = visible_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| {
                let track = queue_lookup
                    .get(id)
                    .copied()
                    .or_else(|| self.state.catalog.track_by_id(id));
                build_queue_row_data(idx, id, track)
            })
            .collect();
        let rows: Arc<[QueueRowData]> = Arc::from(built);
        self.state.catalog.cached_queue_rows = Some(CachedQueueRows {
            queue_generation: queue_gen,
            library_epoch: lib_epoch,
            rows: Arc::clone(&rows),
        });
        rows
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

fn render_empty_queue_panel(tokens: &ThemeTokens) -> AnyElement {
    div()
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
        .into_any_element()
}
