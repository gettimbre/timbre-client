//! Right Queue panel backed by `CachedQueueRows` keyed on `(queue_generation,
//! library_epoch)` so rendering performs zero track-id clones or map rebuilds.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::drawer_queue_row::{
    UpcomingRowMeta, build_queue_row_data, render_now_playing_card, render_upcoming_row,
};
use crate::app::state::remote::preferred_wave_provider;
use crate::app::state::{CachedQueueRows, QueueRowData};
use crate::app::tooltip::TipExt;
use crate::app::widgets::ghost_button;
use crate::icons::Icon;
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, uniform_list};
use std::collections::HashMap;
use std::sync::Arc;
use timbre_client_kernel::{PlaybackState, Track, TrackId};

impl TimbreApp {
    pub(crate) fn render_queue_panel(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.state.theme;
        if self.playback.queue().is_empty() {
            return self.render_empty_queue_panel(tokens, cx);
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
        let view = cx.entity().downgrade();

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
                let source_label = self
                    .playback
                    .active_track()
                    .filter(|t| t.id == active_row.track_id)
                    .map_or_else(
                        || self.state.sources.track_origin_label(&active_row.track_id),
                        |t| self.active_origin_pill(t),
                    );
                col.child(queue_section_heading("Now playing", tokens))
                    .child(render_now_playing_card(
                        active_row,
                        now_art,
                        Some(source_label.as_str()),
                        playing,
                        theme,
                        tokens,
                        &view,
                    ))
            })
            .child(self.render_up_next_header(tokens, cx))
            .child(if upcoming_len == 0 {
                self.render_empty_upcoming(tokens)
            } else {
                self.render_upcoming_list(
                    Arc::clone(&rows),
                    upcoming_start,
                    upcoming_len,
                    span,
                    theme,
                    tokens,
                    view,
                )
            })
            .into_any_element()
    }

    fn render_empty_upcoming(&self, tokens: &ThemeTokens) -> AnyElement {
        div()
            .px(px(10.0))
            .py(px(12.0))
            .text_size(px(12.0))
            .text_color(tokens.ink_faint)
            .child(if self.state.sources.remote.autoplay.fetching {
                "Finding similar tracks..."
            } else {
                "Nothing else queued"
            })
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "uniform list builder needs precomputed slice bounds, scroll handles, and tokens"
    )]
    fn render_upcoming_list(
        &self,
        list_rows: Arc<[QueueRowData]>,
        upcoming_start: usize,
        upcoming_len: usize,
        span: (usize, usize),
        theme: timbre_client_kernel::ThemeMode,
        tokens: &ThemeTokens,
        view: gpui::WeakEntity<Self>,
    ) -> AnyElement {
        let tok = *tokens;
        let list = uniform_list("queue-uniform-list", upcoming_len, move |range, _, cx| {
            range
                .filter_map(|rel| list_rows.get(upcoming_start + rel))
                .map(|row| {
                    let (art, badge, unavail) = view
                        .update(cx, |app, cx| {
                            let sources = &app.state.sources;
                            let badge = sources
                                .remote
                                .autoplay
                                .queue_badge_for(&row.track_id, |pid| {
                                    sources
                                        .provider(pid)
                                        .map_or_else(|| pid.to_owned(), |p| p.display_name.clone())
                                })
                                .or_else(|| sources.provider_badge_label(&row.track_id));
                            let is_active = app
                                .playback
                                .active_track()
                                .is_some_and(|t| t.id == row.track_id);
                            let active_loaded = is_active
                                && (app.state.playback.engine_has_track
                                    || app.state.playback.playback_state
                                        != timbre_client_kernel::PlaybackState::Stopped);
                            (
                                app.cover_image(row.art_id.as_ref(), ArtSize::Mini, cx),
                                badge,
                                app.state
                                    .track_row_unavailability(&row.track_id, active_loaded),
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
        .track_scroll(&self.queue_scroll);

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

    fn render_up_next_header(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.state.sources.remote.autoplay.enabled;
        let tip = if on {
            "Autoplay is on: queue refills with similar tracks"
        } else {
            "Autoplay is off"
        };
        div()
            .px(px(10.0))
            .pt(px(6.0))
            .pb(px(2.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_secondary)
                    .child("Up next"),
            )
            .child(
                div()
                    .id("q-autoplay-toggle")
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(999.0))
                    .cursor_pointer()
                    .bg(if on {
                        tokens.accent_soft_fill
                    } else {
                        tokens.control_fill
                    })
                    .hover(|s| s.bg(tokens.hover_fill))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if on { tokens.accent } else { tokens.ink_faint })
                    .tip(tip, self.state.theme)
                    .on_click(cx.listener(|this, _, _, cx| this.action_toggle_autoplay(cx)))
                    .child("\u{221e} Autoplay"),
            )
            .into_any_element()
    }

    fn render_empty_queue_panel(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let wave_name =
            preferred_wave_provider(&self.state.sources.providers).map(|p| p.display_name.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.0))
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
            .when_some(wave_name, |col, provider_name| {
                col.child(
                    div().pt(px(8.0)).child(
                        ghost_button("q-empty-wave", Some(Icon::Wave), "My wave", false, tokens)
                            .tip(
                                format!("Start My wave on {provider_name}"),
                                self.state.theme,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_start_preferred_wave(cx);
                            })),
                    ),
                )
            })
            .into_any_element()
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
