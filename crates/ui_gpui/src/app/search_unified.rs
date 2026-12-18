//! Unified deduplicated Search view (`SearchScope::All`): renders Frame-0
//! library and favorites hits at the top, seamlessly merges deduplicated
//! multi-provider results with best-quality primary selection, and reveals
//! inline source switchers without resetting scroll position.

use crate::app::TimbreApp;
use crate::app::layout::content_card_inner_width;
use crate::app::motion::LOADING_HINT_DELAY;
use crate::app::search_results::ensure_cached_search;
use crate::app::widgets::section_heading;
use crate::brand_mark::brand_mark;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*};
use std::time::Instant;
use timbre_client_core::{build_instant_local_hits, merge_unified_results, short_source_name};
use timbre_client_kernel::{EntityKind, UnifiedSearchItem};

const INSTANT_LOCAL_LIMIT: usize = 20;

impl TimbreApp {
    /// Render the `SearchScope::All` unified results area for non-empty `trimmed`.
    pub(crate) fn render_unified_search_body(
        &mut self,
        trimmed: &str,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ensure_cached_search(&mut self.state, trimmed);
        let matching_albums = self
            .state
            .catalog
            .cached_search
            .as_ref()
            .map_or_else(Vec::new, |c| c.albums.clone());

        let instant_local = build_instant_local_hits(
            trimmed,
            &self.state.catalog.tracks,
            &self.state.catalog.track_index,
            &self.state.catalog.favorite_tracks,
            &self.state.catalog.favorite_track_ids,
            &self.state.sources.entities_by_id,
            &self.state.sources.providers,
            &self.state.catalog.search_index,
            INSTANT_LOCAL_LIMIT,
        );
        let server_items = if self.state.sources.unified.query == trimmed {
            self.state.sources.unified.items.clone()
        } else {
            Vec::new()
        };
        let merged = merge_unified_results(&instant_local, server_items);

        let mut col = div().w_full().flex().flex_col().gap(px(16.0));
        col = self.append_unified_banners(col, tokens, cx);

        let mut library_and_fav: Vec<UnifiedSearchItem> = Vec::new();
        let mut from_providers: Vec<UnifiedSearchItem> = Vec::new();
        for item in merged {
            if item.kind != EntityKind::Track {
                continue;
            }
            if item.in_library || item.is_favorite {
                library_and_fav.push(item);
            } else {
                from_providers.push(item);
            }
        }

        let is_loading = self.state.sources.unified.loading;
        let show_loading_hint =
            is_loading
                && self.state.sources.unified.started_at.is_some_and(|t| {
                    Instant::now().saturating_duration_since(t) >= LOADING_HINT_DELAY
                });

        if library_and_fav.is_empty() && from_providers.is_empty() && matching_albums.is_empty() {
            return render_unified_loading_or_empty(
                col,
                trimmed,
                is_loading,
                show_loading_hint,
                tokens,
            );
        }

        if !library_and_fav.is_empty() {
            col = col.child(self.render_unified_track_section(
                "In your library & favorites",
                "uni-lib",
                &library_and_fav,
                tokens,
                cx,
            ));
        }

        if !from_providers.is_empty() {
            col = col.child(self.render_unified_track_section(
                "All sources",
                "uni-rem",
                &from_providers,
                tokens,
                cx,
            ));
        } else if show_loading_hint {
            col = col.child(
                div()
                    .px(px(2.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child("Searching connected sources..."),
            );
        }

        if !matching_albums.is_empty() {
            let inner_w = content_card_inner_width(
                window,
                self.state.sidebar_open,
                self.state.right_drawer_open,
                self.measured_stage_width_px.get(),
            );
            let album_cards = self.render_search_albums(&matching_albums, inner_w, tokens, cx);
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(section_heading("Albums", tokens))
                    .child(album_cards),
            );
        }

        col.into_any_element()
    }

    fn append_unified_banners(
        &mut self,
        mut col: gpui::Div,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        if let Some(degraded) = &self.state.sources.unified.degraded {
            col = col.child(
                div()
                    .px(px(2.0))
                    .text_size(px(11.5))
                    .text_color(tokens.ink_faint)
                    .child(format!("Partial results: {degraded}")),
            );
        }
        if let Some(err) = &self.state.sources.unified.error {
            col = col.child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(tokens.heart_active.opacity(0.11))
                    .border_1()
                    .border_color(tokens.heart_active.opacity(0.28))
                    .text_size(px(12.0))
                    .text_color(tokens.heart_active)
                    .child(err.clone()),
            );
        }
        if let Some(picker) = self.render_remote_playlist_picker(tokens, cx) {
            col = col.child(picker);
        }
        col
    }

    fn render_unified_track_section(
        &self,
        title: &'static str,
        id_prefix: &'static str,
        items: &[UnifiedSearchItem],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, item) in items.iter().enumerate() {
            rows = rows.child(self.render_unified_item_block(id_prefix, idx, item, tokens, cx));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(section_heading(title, tokens))
            .child(rows)
            .into_any_element()
    }

    fn render_unified_item_block(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &UnifiedSearchItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = self.state.sources.unified.expanded_source_picker.as_deref()
            == Some(item.id.as_str())
            && item.sources.len() > 1;
        let row = self.render_unified_track_row(id_prefix, idx, item, expanded, tokens, cx);
        if !expanded {
            return row;
        }
        let strip = render_source_switcher_strip(id_prefix, idx, item, tokens, cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(row)
            .child(strip)
            .into_any_element()
    }
}

fn render_source_switcher_strip(
    id_prefix: &'static str,
    row_idx: usize,
    item: &UnifiedSearchItem,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut pills = div()
        .w_full()
        .pl(px(64.0))
        .pr(px(12.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(tokens.control_fill)
        .border_1()
        .border_color(tokens.surface_line)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .mr(px(4.0))
                .child("Play from"),
        );

    for (src_idx, src) in item.sources.iter().enumerate() {
        let is_primary = src.id == item.id;
        let name = short_source_name(&src.source, &src.source_name);
        let label = if src.quality.label.is_empty() {
            name
        } else {
            format!("{name} \u{00b7} {}", src.quality.label)
        };
        let item_clone = item.clone();
        let chosen_id = src.id.clone();
        let playable = src.playable;
        let mut chip = div()
            .id((
                id_prefix,
                row_idx.saturating_mul(64).saturating_add(src_idx),
            ))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(if is_primary {
                tokens.ink_secondary
            } else {
                tokens.surface_line
            })
            .bg(if is_primary {
                tokens.active_fill
            } else {
                gpui::transparent_black()
            })
            .text_size(px(11.0))
            .font_weight(if is_primary {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if playable {
                tokens.ink_primary
            } else {
                tokens.ink_faint
            });

        if playable {
            chip = chip
                .cursor_pointer()
                .hover(|s| s.bg(tokens.hover_fill))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.action_play_unified_item(&item_clone, Some(chosen_id.as_str()), cx);
                }));
        } else {
            chip = chip.opacity(0.55);
        }
        pills = pills.child(chip.child(label));
    }

    pills.into_any_element()
}

fn render_unified_loading_or_empty(
    col: gpui::Div,
    trimmed: &str,
    is_loading: bool,
    show_loading_hint: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    if is_loading {
        if show_loading_hint {
            col.child(
                div()
                    .py(px(28.0))
                    .text_size(px(13.0))
                    .text_color(tokens.ink_faint)
                    .child("Searching library and connected sources..."),
            )
            .into_any_element()
        } else {
            col.into_any_element()
        }
    } else {
        col.child(render_unified_empty(trimmed, tokens))
            .into_any_element()
    }
}

fn render_unified_empty(trimmed: &str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .w_full()
        .pt(px(80.0))
        .pb(px(32.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .w(px(40.0))
                .h(px(40.0))
                .flex_shrink_0()
                .overflow_hidden()
                .child(brand_mark(40.0, tokens)),
        )
        .child(
            div()
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_primary)
                .child("No matches across your sources"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.ink_faint)
                .child(format!("Nothing matched \"{trimmed}\"")),
        )
        .into_any_element()
}
