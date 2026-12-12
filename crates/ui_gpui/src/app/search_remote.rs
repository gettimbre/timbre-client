//! Scoped provider search segmented switcher and remote search results view
//! inside `Route::Search`. Shared remote track rows and playlist pickers live
//! in `remote_item_row.rs`.

use crate::app::TimbreApp;
use crate::app::motion::LOADING_HINT_DELAY;
use crate::app::state::{Route, SearchScope};
use crate::app::widgets::secondary_button;
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{AnyElement, AnyView, Context, FontWeight, div, hsla, prelude::*, px};
use std::time::Instant;
use timbre_client_kernel::{ProviderHealth, ProviderStatus};

impl TimbreApp {
    /// Render the Library / Provider segmented scope control in `Route::Search`
    /// when the server exposes at least one searchable external provider.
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
        let lib_active = self.state.sources.search_scope == SearchScope::Library;
        let mut group = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .border_1()
            .border_color(tokens.surface_line)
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
                                .child(
                                    AnyView::from(self.search_empty_sphere.clone())
                                        .cached(cached_fixed(40.0, 40.0)),
                                ),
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
        if let Some(note) = &self.state.sources.remote_search_degraded {
            col = col.child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(tokens.control_fill)
                    .border_1()
                    .border_color(tokens.surface_line)
                    .text_size(px(12.0))
                    .text_color(tokens.ink_secondary)
                    .child(note.clone()),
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
        .px(px(12.0))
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
