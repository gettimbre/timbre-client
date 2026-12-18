//! Reusable source filter chips, quiet provider badges, and the empty-library
//! prompt directing users to `Sources`.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::app::state::unified::SourceFilter;
use crate::app::widgets::text_tab;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};

/// Quiet source badge attached to remote catalog and Home items.
pub(crate) fn render_source_badge(label: &str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .h(px(18.0))
        .rounded(px(4.0))
        .bg(tokens.control_fill)
        .border_1()
        .border_color(tokens.surface_line)
        .flex()
        .items_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .child(label.to_owned())
        .into_any_element()
}

impl TimbreApp {
    /// Human-readable short badge label for a provider id.
    pub(crate) fn provider_display_label(&self, provider_id: &str) -> String {
        self.state
            .sources
            .provider(provider_id)
            .map_or_else(|| provider_id.to_owned(), |p| p.display_name.clone())
    }

    /// Render the single row of source filter chips (`All`, `Local`, providers).
    /// Returns `None` when zero or one source exists.
    pub(crate) fn render_source_filter_bar(
        &self,
        id_prefix: &'static str,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chips = self
            .state
            .catalog
            .unified
            .filter_chips(|pid| self.provider_display_label(pid));
        if chips.is_empty() {
            return None;
        }
        let active = &self.state.catalog.unified.source_filter;
        let mut row = div()
            .flex_shrink_0()
            .w_full()
            .px(px(24.0))
            .pb(px(10.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0));
        for (idx, (filter, label)) in chips.into_iter().enumerate() {
            let is_active = *active == filter;
            row = row.child(
                text_tab((id_prefix, idx), label, is_active, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.action_set_source_filter(filter.clone(), cx);
                    },
                )),
            );
        }
        Some(row.into_any_element())
    }

    /// Empty state when no local or provider source exists yet, offering a
    /// direct link to `Sources`.
    pub(crate) fn render_no_source_empty(
        &self,
        message: &'static str,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_1()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_secondary)
                    .child(message),
            )
            .when(!self.state.connection.offline_mode, |col| {
                col.child(
                    div()
                        .id("empty-go-sources")
                        .px(px(14.0))
                        .h(px(32.0))
                        .rounded(px(8.0))
                        .bg(tokens.control_fill)
                        .border_1()
                        .border_color(tokens.surface_line)
                        .flex()
                        .items_center()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens.hover_fill))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.navigate(Route::Sources, Some(window), cx);
                        }))
                        .child("Open sources"),
                )
            })
            .into_any_element()
    }

    pub(crate) fn action_set_source_filter(
        &mut self,
        filter: SourceFilter,
        cx: &mut Context<Self>,
    ) {
        let album_filter = self.state.catalog.album_filter;
        let track_sort = self.state.catalog.track_sort;
        self.state
            .catalog
            .unified
            .set_source_filter(filter, album_filter, track_sort);
        self.album_grid_scroll
            .scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.tracks_scroll
            .scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.artists_scroll
            .scroll_to_item(0, gpui::ScrollStrategy::Top);
        cx.notify();
    }
}
