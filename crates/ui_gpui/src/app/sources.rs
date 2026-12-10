//! External Sources management view (`Route::Sources`) displaying live
//! provider status cards and a remote collections browser. Inline account-link
//! cards live in `sources_link.rs`.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::sources_link::{muted_hint, source_capability_pill};
use crate::app::surface::card_page_header;
use crate::app::widgets::{
    borderless_icon_button, empty_stage, primary_button, secondary_button, section_heading,
};
use crate::icons::{Icon, icon};
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, prelude::*, px};
use timbre_client_kernel::{ProviderHealth, ProviderItem, ProviderStatus};

impl TimbreApp {
    pub(crate) fn render_sources_view(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = self.state.sources.providers.len();
        let summary = (count > 0).then(|| {
            if count == 1 {
                "1 source".to_owned()
            } else {
                format!("{count} sources")
            }
        });
        let refresh = Some(
            borderless_icon_button("src-refresh", Icon::Refresh, 15.0, 32.0, false, tokens)
                .on_click(cx.listener(|this, _, _, cx| this.action_refresh_providers(cx)))
                .into_any_element(),
        );
        let header = card_page_header("Sources", summary, refresh, tokens);

        if self.state.sources.providers.is_empty() {
            return div()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .child(empty_stage(
                    "No external sources configured on this server",
                    tokens,
                ));
        }

        let cards = self.render_provider_cards(tokens, cx);
        let collections_panel = self.render_sources_collections(tokens, cx);
        let picker = self.render_remote_playlist_picker(tokens, cx);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(smooth_scroll_div(
                &self.sources_scroll,
                &self.smooth_scrolls.sources,
                self.state.reduce_motion,
                div()
                    .id("sources-view-scroll")
                    .track_scroll(&self.sources_scroll)
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pt(px(6.0))
                    .pb(px(28.0))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(20.0))
                            .child(cards)
                            .when_some(picker, gpui::ParentElement::child)
                            .when_some(collections_panel, gpui::ParentElement::child),
                    ),
            ))
    }

    fn render_provider_cards(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().w_full().flex().flex_col().gap(px(12.0));
        for (idx, provider) in self.state.sources.providers.iter().enumerate() {
            col = col.child(self.render_provider_card(idx, provider, tokens, cx));
            if let Some(flow) = &self.state.sources.active_link
                && flow.provider_id == provider.id
            {
                col = col.child(self.render_link_flow_card(flow, tokens, cx));
            }
        }
        col.into_any_element()
    }

    fn render_provider_card(
        &self,
        idx: usize,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (dot_color, health_label) = match provider.health {
            ProviderHealth::Ready => (hsla(0.39, 0.62, 0.48, 1.0), "Ready"),
            ProviderHealth::Starting => (hsla(0.11, 0.85, 0.56, 1.0), "Starting"),
            ProviderHealth::Degraded => (hsla(0.11, 0.85, 0.56, 1.0), "Degraded"),
            ProviderHealth::Failed => (tokens.heart_active, "Offline"),
        };
        let account_line = if !provider.auth_kind.requires_account() {
            "No account required".to_owned()
        } else if provider.account_linked {
            match &provider.account_display {
                Some(label) if !label.trim().is_empty() => format!("Connected as {label}"),
                _ => "Account connected".to_owned(),
            }
        } else {
            "Account not connected".to_owned()
        };

        let actions = self.render_provider_card_actions(idx, provider, tokens, cx);
        let mut tags = div().flex().items_center().gap(px(6.0));
        if provider.supports_search {
            tags = tags.child(source_capability_pill("Search", tokens));
        }
        if provider.supports_collections {
            tags = tags.child(source_capability_pill("Collections", tokens));
        }

        div()
            .id(("src-card", idx))
            .w_full()
            .p(px(16.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_primary)
                                    .child(provider.display_name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(dot_color),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(tokens.ink_secondary)
                                            .child(health_label),
                                    ),
                            )
                            .when(!provider.version.is_empty(), |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(tokens.ink_faint)
                                        .child(format!("v{}", provider.version)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(account_line),
                    )
                    .child(tags),
            )
            .child(actions)
            .into_any_element()
    }

    fn render_provider_card_actions(
        &self,
        idx: usize,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_browse = provider.supports_collections
            && provider.health == ProviderHealth::Ready
            && (!provider.auth_kind.requires_account() || provider.account_linked);
        let is_browsing = self.state.sources.selected_provider.as_deref() == Some(&provider.id);
        let pid_browse = provider.id.clone();
        let pid_auth = provider.id.clone();
        let mut actions = div().flex_shrink_0().flex().items_center().gap(px(8.0));
        if can_browse {
            actions = actions.child(
                secondary_button(("src-browse", idx), "Browse", is_browsing, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_browse_provider_collections(pid_browse.clone(), cx);
                    }),
                ),
            );
        }
        if provider.auth_kind.requires_account() {
            if provider.account_linked {
                actions = actions.child(
                    secondary_button(("src-unlink", idx), "Disconnect", false, tokens).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.action_unlink_provider(pid_auth.clone(), cx);
                        }),
                    ),
                );
            } else {
                actions = actions.child(
                    primary_button(("src-link", idx), "Connect", tokens).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.action_begin_provider_link(pid_auth.clone(), cx);
                        },
                    )),
                );
            }
        }
        actions.into_any_element()
    }

    fn render_sources_collections(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let provider_id = self.state.sources.selected_provider.as_ref()?.clone();
        let display_name = self
            .state
            .sources
            .provider(&provider_id)
            .map_or_else(|| provider_id.clone(), |p| p.display_name.clone());

        let mut section = div().w_full().flex().flex_col().gap(px(12.0));
        if let Some((_, title)) = &self.state.sources.selected_collection {
            let pid_back = provider_id.clone();
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        borderless_icon_button(
                            "src-col-back",
                            Icon::ChevronLeft,
                            15.0,
                            28.0,
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_browse_provider_collections(pid_back.clone(), cx);
                        })),
                    )
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(format!("{display_name} - {title}")),
                    ),
            );
            if self.state.sources.loading_collections {
                section = section.child(muted_hint("Loading tracks...", tokens));
            } else if self.state.sources.collection_items.is_empty() {
                section = section.child(muted_hint("This collection has no tracks.", tokens));
            } else {
                let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
                for (idx, item) in self.state.sources.collection_items.iter().enumerate() {
                    rows = rows.child(self.render_remote_item_row(
                        "src-col-item",
                        idx,
                        item,
                        tokens,
                        cx,
                    ));
                }
                section = section.child(rows);
            }
        } else {
            section = section.child(section_heading("Collections", tokens));
            if self.state.sources.loading_collections {
                section = section.child(muted_hint("Loading collections...", tokens));
            } else if self.state.sources.collections.is_empty() {
                section = section.child(muted_hint(
                    "No collections returned by this source.",
                    tokens,
                ));
            } else {
                let mut list = div().w_full().flex().flex_col().gap(px(4.0));
                for (idx, col_item) in self.state.sources.collections.iter().enumerate() {
                    list = list.child(render_collection_row(
                        idx,
                        &provider_id,
                        col_item,
                        tokens,
                        cx,
                    ));
                }
                section = section.child(list);
            }
        }
        Some(section.into_any_element())
    }
}

fn render_collection_row(
    idx: usize,
    provider_id: &str,
    item: &ProviderItem,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let pid = provider_id.to_owned();
    let cid = item
        .id
        .split_once('~')
        .map_or_else(|| item.id.clone(), |(_, native)| native.to_owned());
    let title = item.title.clone();
    div()
        .id(("src-col", idx))
        .w_full()
        .h(px(44.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_open_provider_collection(pid.clone(), cid.clone(), title.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(icon(Icon::Playlists, 15.0, tokens.ink_secondary))
                .child(
                    div()
                        .min_w(px(0.0))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(item.title.clone()),
                ),
        )
        .child(icon(Icon::ArrowRight, 14.0, tokens.ink_faint))
        .into_any_element()
}
