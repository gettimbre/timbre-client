//! External Sources management view (`Route::Sources`) displaying live
//! provider status cards and a spring-animated remote collections browser.
//! Inline account-link cards and collection rows live in `sources_link.rs`.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::{LOADING_HINT_DELAY, motion_wrap_flow};
use crate::app::sources_link::{
    muted_hint, provider_account_summary, provider_health_pill, render_collection_row,
    source_capability_pill,
};
use crate::app::surface::card_page_header;
use crate::app::widgets::{
    borderless_icon_button, empty_stage, primary_button, secondary_button, section_heading,
    with_tnum,
};
use crate::icons::Icon;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, FontWeight, div, prelude::*, px};
use std::time::Instant;
use timbre_client_kernel::{ProviderHealth, ProviderStatus};

impl TimbreApp {
    pub(crate) fn render_sources_view(
        &mut self,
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

        let now = Instant::now();
        let cards = self.render_provider_cards(now, tokens, cx);
        let picker = self.render_remote_playlist_picker(tokens, cx);
        let collections_panel = self.render_sources_collections(now, tokens, cx);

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

    fn render_provider_cards(
        &mut self,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let link_sample = self.state.sources.link_flow_motion.sample(now);
        let link_veil: Background = link_sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.surface.opacity(alpha).into(),
        );
        let active_link = self.state.sources.active_link.clone();
        let providers = self.state.sources.providers.clone();

        let mut col = div().w_full().flex().flex_col().gap(px(12.0));
        for (idx, provider) in providers.iter().enumerate() {
            col = col.child(self.render_provider_card(idx, provider, tokens, cx));
            if let Some(flow) = &active_link
                && flow.provider_id == provider.id
            {
                let card = self.render_link_flow_card(flow, now, tokens, cx);
                col = col.child(motion_wrap_flow(card, link_sample, link_veil, 12.0));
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
        let health_pill = provider_health_pill(provider.health, tokens);
        let account_line = provider_account_summary(provider);

        let is_browsing = self.state.sources.selected_provider.as_deref() == Some(&provider.id);
        let border_col = if is_browsing {
            tokens.accent.opacity(0.35)
        } else {
            tokens.surface_line
        };
        let actions = self.render_provider_card_actions(idx, provider, tokens, cx);
        let mut tags = div().flex().items_center().gap(px(6.0)).pt(px(2.0));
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
            .rounded(px(12.0))
            .bg(tokens.control_fill)
            .border_1()
            .border_color(border_col)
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
                            .child(health_pill)
                            .when(!provider.version.is_empty(), |row| {
                                row.child(
                                    with_tnum(
                                        div().text_size(px(11.0)).text_color(tokens.ink_faint),
                                    )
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
        &mut self,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let provider_id = self.state.sources.selected_provider.as_ref()?.clone();
        let display_name = self
            .state
            .sources
            .provider(&provider_id)
            .map_or_else(|| provider_id.clone(), |p| p.display_name.clone());
        let show_loading_hint = self.state.sources.loading_collections
            && self
                .state
                .sources
                .loading_collections_since
                .is_some_and(|t| now.saturating_duration_since(t) >= LOADING_HINT_DELAY);
        let sample = self.state.sources.collections_motion.sample(now);
        let veil_bg: Background = sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.surface.opacity(alpha).into(),
        );

        let section = if let Some((_, title)) = &self.state.sources.selected_collection {
            self.render_collection_detail(
                &provider_id,
                &display_name,
                title,
                show_loading_hint,
                tokens,
                cx,
            )
        } else {
            self.render_collection_list(&provider_id, show_loading_hint, tokens, cx)
        };
        Some(motion_wrap_flow(section, sample, veil_bg, 8.0))
    }

    fn render_collection_detail(
        &self,
        provider_id: &str,
        display_name: &str,
        title: &str,
        show_loading_hint: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pid_back = provider_id.to_owned();
        let mut section = div().w_full().flex().flex_col().gap(px(12.0)).child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    borderless_icon_button(
                        "src-col-back",
                        Icon::ChevronLeft,
                        15.0,
                        30.0,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_browse_provider_collections(pid_back.clone(), cx);
                    })),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_faint)
                        .child(display_name.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_faint)
                        .child("/"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(title.to_owned()),
                ),
        );
        if self.state.sources.loading_collections {
            if show_loading_hint {
                section = section.child(muted_hint("Loading tracks...", tokens));
            }
        } else if self.state.sources.collection_items.is_empty() {
            section = section.child(muted_hint("This collection has no tracks.", tokens));
        } else {
            let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
            for (idx, item) in self.state.sources.collection_items.iter().enumerate() {
                rows =
                    rows.child(self.render_remote_item_row("src-col-item", idx, item, tokens, cx));
            }
            section = section.child(rows);
        }
        section.into_any_element()
    }

    fn render_collection_list(
        &self,
        provider_id: &str,
        show_loading_hint: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut section = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_heading("Collections", tokens));
        if self.state.sources.loading_collections {
            if show_loading_hint {
                section = section.child(muted_hint("Loading collections...", tokens));
            }
        } else if self.state.sources.collections.is_empty() {
            section = section.child(muted_hint(
                "No collections returned by this source.",
                tokens,
            ));
        } else {
            let mut list = div().w_full().flex().flex_col().gap(px(4.0));
            for (idx, col_item) in self.state.sources.collections.iter().enumerate() {
                list = list.child(render_collection_row(
                    self,
                    idx,
                    provider_id,
                    col_item,
                    tokens,
                    cx,
                ));
            }
            section = section.child(list);
        }
        section.into_any_element()
    }
}
