//! Scoped provider search segmented switcher and remote search results view
//! inside `Route::Search`. Shared remote track rows and playlist pickers live
//! in `remote_item_row.rs`.

use crate::app::TimbreApp;
use crate::app::layout::content_card_inner_width;
use crate::app::motion::LOADING_HINT_DELAY;
use crate::app::state::{Route, SearchScope};
use crate::app::widgets::secondary_button;
use crate::brand_mark::brand_mark;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Window, div, hsla, prelude::*};
use std::time::Instant;
use timbre_client_core::source_notes::degraded_caption;
use timbre_client_kernel::{ProviderHealth, ProviderStatus};

impl TimbreApp {
    /// Render the Library / Provider segmented scope control in `Route::Search`
    /// when the server exposes at least one searchable external provider.
    /// Search field with the scope switcher beside it, or below it when the
    /// card is too narrow for both.
    pub(crate) fn render_search_row(
        &self,
        search_box: AnyElement,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let avail_w = content_card_inner_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let tabs_w = self.scope_tabs_estimated_width();
        let inline = avail_w >= tabs_w + 12.0 + 280.0;
        // The switcher wraps internally, so inline it needs a fixed width or
        // layout gives it its narrowest wrapped size and it paints over the field.
        let scope_tabs = self.render_search_scope_tabs(tokens, cx).map(|tabs| {
            div()
                .flex_none()
                .when(inline, |d| d.w(px(tabs_w)))
                .child(tabs)
        });
        div()
            .w_full()
            .flex()
            .gap(px(12.0))
            .map(|row| {
                if inline {
                    row.items_center()
                } else {
                    row.flex_col()
                }
            })
            .child(div().flex_1().min_w(px(0.0)).child(search_box))
            .when_some(scope_tabs, gpui::ParentElement::child)
            .into_any_element()
    }

    /// Rough width of the scope switcher for choosing one row or two; text is
    /// not measured, so it errs wide by assuming 7px per character.
    pub(crate) fn scope_tabs_estimated_width(&self) -> f32 {
        let segment = |label: &str, dot: bool| {
            let chars = u16::try_from(label.chars().count()).unwrap_or(u16::MAX);
            f32::from(chars) * 7.0 + 20.0 + if dot { 12.0 } else { 0.0 }
        };
        let base = segment("All", false) + segment("Library", false) + 2.0;
        self.state
            .sources
            .searchable_providers()
            .map(|p| segment(&p.display_name, true))
            .fold(base, |sum, w| sum + w + 2.0)
    }

    pub(crate) fn render_search_scope_tabs(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.state.connection.offline_mode {
            return None;
        }
        let searchable: Vec<(String, String, ProviderHealth, bool)> = self
            .state
            .sources
            .searchable_providers()
            .map(|p| {
                (
                    p.id.clone(),
                    p.display_name.clone(),
                    p.health,
                    !p.needs_link(),
                )
            })
            .collect();
        if searchable.is_empty() {
            return None;
        }
        let all_active = self.state.sources.search_scope == SearchScope::All;
        let lib_active = self.state.sources.search_scope == SearchScope::Library;
        let mut group = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.0))
            .flex_shrink_0()
            .child(
                scope_segment("srch-scope-all", "All", all_active, None, tokens).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.action_set_search_scope(SearchScope::All, cx);
                    }),
                ),
            )
            .child(
                scope_segment("srch-scope-lib", "Library", lib_active, None, tokens).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.action_set_search_scope(SearchScope::Library, cx);
                    }),
                ),
            );
        for (idx, (pid, label, health, usable)) in searchable.into_iter().enumerate() {
            let active = self.state.sources.search_scope == SearchScope::Provider(pid.clone());
            let dot = match health {
                ProviderHealth::Ready if usable => Some(hsla(0.39, 0.62, 0.48, 0.90)),
                ProviderHealth::Ready | ProviderHealth::Disabled => Some(tokens.ink_faint),
                ProviderHealth::Starting | ProviderHealth::Degraded => {
                    Some(hsla(0.11, 0.85, 0.56, 0.90))
                }
                ProviderHealth::Failed => Some(tokens.heart_active),
            };
            group = group.child(
                scope_segment(("srch-scope-prov", idx), label, active, dot, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_set_search_scope(SearchScope::Provider(pid.clone()), cx);
                    }),
                ),
            );
        }
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .child(group)
                .into_any_element(),
        )
    }

    /// Render the remote provider search results area inside `Route::Search`.
    pub(crate) fn render_remote_search_body(
        &mut self,
        provider_id: &str,
        trimmed: &str,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider = self.state.sources.provider(provider_id);
        let display_name =
            provider.map_or_else(|| provider_id.to_owned(), |p| p.display_name.clone());
        let needs_link = provider.is_some_and(ProviderStatus::needs_link);
        let col = self.render_remote_search_banners(&display_name, needs_link, tokens, cx);

        if trimmed.is_empty() {
            return col
                .child(
                    div()
                        .w_full()
                        .pt(px(88.0))
                        .pb(px(32.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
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
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_primary)
                                .child(format!("Search {display_name}")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(tokens.ink_secondary)
                                .child("Type to query remote tracks without leaving Timbre"),
                        ),
                )
                .into_any_element();
        }
        if self.state.sources.remote_search_loading {
            let show_hint = self
                .state
                .sources
                .remote_search_started_at
                .is_some_and(|t| Instant::now().saturating_duration_since(t) >= LOADING_HINT_DELAY);
            if show_hint {
                return col
                    .child(
                        div()
                            .py(px(28.0))
                            .text_size(px(13.0))
                            .text_color(tokens.ink_faint)
                            .child(format!("Searching {display_name}...")),
                    )
                    .into_any_element();
            }
            return col.into_any_element();
        }
        if self.state.sources.remote_search_items.is_empty() {
            return col
                .child(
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
                                .text_size(px(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_primary)
                                .child(format!("No {display_name} matches")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(tokens.ink_faint)
                                .child(format!("Nothing matched \"{trimmed}\"")),
                        ),
                )
                .into_any_element();
        }

        let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, item) in self.state.sources.remote_search_items.iter().enumerate() {
            rows =
                rows.child(self.render_remote_item_row("srch-rem", idx, item, false, tokens, cx));
        }
        col.child(rows).into_any_element()
    }

    fn render_remote_search_banners(
        &mut self,
        display_name: &str,
        needs_link: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut col = div().w_full().flex().flex_col().gap(px(12.0));
        if needs_link {
            col = col.child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(tokens.control_fill)
                    .border_1()
                    .border_color(tokens.surface_line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_secondary)
                            .child(format!(
                                "Connect your {display_name} account in Sources to search and play tracks."
                            )),
                    )
                    .child(
                        secondary_button("srch-open-sources", "Open Sources", false, tokens)
                            .h(px(30.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.navigate(Route::Sources, Some(window), cx);
                            })),
                    ),
            );
        }
        if let Some(caption) = self
            .state
            .sources
            .remote_search_degraded
            .as_deref()
            .and_then(degraded_caption)
        {
            col = col.child(
                div()
                    .px(px(2.0))
                    .text_size(px(11.5))
                    .text_color(tokens.ink_faint)
                    .child(caption),
            );
        }
        if let Some(err) = &self.state.sources.remote_search_error {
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
}

pub(crate) fn scope_segment(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    active: bool,
    dot_color: Option<gpui::Hsla>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, weight) = if active {
        (tokens.active_fill, tokens.ink_primary, FontWeight::SEMIBOLD)
    } else {
        (
            gpui::transparent_black(),
            tokens.ink_secondary,
            FontWeight::MEDIUM,
        )
    };
    div()
        .id(id)
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(7.0))
        .bg(bg)
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.5))
        .font_weight(weight)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                tokens.active_fill
            } else {
                tokens.hover_fill
            })
            .text_color(tokens.ink_primary)
        })
        .active(|s| s.opacity(0.84))
        .when_some(dot_color, |row, col| {
            row.child(div().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(col))
        })
        .child(label.into())
}
