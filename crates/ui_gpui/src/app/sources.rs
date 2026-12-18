//! External Sources management view (`Route::Sources`) displaying live
//! provider status cards and a spring-animated remote collections browser.
//! Inline account-link cards and collection rows live in `sources_link.rs`,
//! the collections panel in `sources_collections.rs`.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::{LOADING_HINT_DELAY, motion_wrap_flow};
use crate::app::sources_link::{provider_account_summary, provider_health_pill};
use crate::app::sources_setup::{
    setup_badge_pill, shows_health_pill, source_capabilities_line, version_label,
};
use crate::app::sources_setup_card::{has_wizard, provider_health_state_pill};
use crate::app::state::remote::provider_personal_wave_ready;
use crate::app::surface::{SCROLL_END_PAD_PX, card_page_header};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{borderless_icon_button, empty_stage, ghost_button, with_tnum};
use crate::icons::Icon;
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, ElementId, FontWeight, div, prelude::*};
use std::time::Instant;
use timbre_client_core::auth_flows::SetupBadge;
use timbre_client_kernel::{ProviderHealth, ProviderHealthState, ProviderStatus};

/// Stable element id bound to a provider id rather than its list index so
/// hover/tooltip/click state never shifts across refreshes.
pub(crate) fn provider_el_id(prefix: &str, provider_id: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{provider_id}").into())
}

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
                    .pb(px(SCROLL_END_PAD_PX))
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
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );
        let active_link = self.state.sources.active_link.clone();
        let providers = self.state.sources.providers.clone();

        let mut col = div().w_full().flex().flex_col().gap(px(12.0));
        for provider in &providers {
            col = col.child(self.render_provider_card(provider, tokens, cx));
            if let Some(flow) = &active_link
                && flow.provider_id == provider.id
            {
                let card = self.render_link_flow_card(flow, now, tokens, cx);
                col = col.child(motion_wrap_flow(card, link_sample, link_veil, 12.0));
            }
            col = self.push_setup_panels(col, provider, now, tokens, cx);
        }
        col.into_any_element()
    }

    fn render_provider_card(
        &self,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let badge = SetupBadge::of(provider);
        let state_pill = provider
            .setup
            .enabled
            .then(|| provider_health_state_pill(provider.health_state, tokens))
            .flatten();
        let show_legacy_health = state_pill.is_none() && shows_health_pill(&badge, provider.health);
        let health_pill = div()
            .flex()
            .gap(px(6.0))
            .child(setup_badge_pill(&badge, tokens))
            .when_some(state_pill, gpui::ParentElement::child)
            .when(show_legacy_health, |row| {
                row.child(provider_health_pill(provider.health, tokens))
            });
        let card_note = self.setup_card_note(provider, tokens);
        let account_line = provider_account_summary(provider);
        let full_account = provider
            .account_display
            .clone()
            .filter(|full| provider.account_linked && full.trim().chars().count() > 18);

        let is_browsing = self.state.sources.selected_provider.as_deref() == Some(&provider.id);
        let border_col = if is_browsing {
            tokens.accent.opacity(0.35)
        } else {
            tokens.surface_line
        };
        let actions = self.render_provider_card_actions(provider, tokens, cx);
        let tags = source_capabilities_line(provider, tokens);

        div()
            .id(provider_el_id("src-card", &provider.id))
            .w_full()
            .px(px(18.0))
            .py(px(16.0))
            .rounded(px(12.0))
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
                            .when_some(version_label(&provider.version), |row, version| {
                                row.child(
                                    with_tnum(
                                        div().text_size(px(11.0)).text_color(tokens.ink_faint),
                                    )
                                    .child(version),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(provider_el_id("src-account", &provider.id))
                            .text_size(px(12.0))
                            .text_color(tokens.ink_faint)
                            .when_some(full_account, |d, full| d.tip(full, self.state.theme))
                            .child_ellipsis(account_line),
                    )
                    .when_some(tags, gpui::ParentElement::child)
                    .when_some(card_note, gpui::ParentElement::child),
            )
            .child(actions)
            .into_any_element()
    }

    fn render_provider_card_actions(
        &self,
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
                ghost_button(
                    provider_el_id("src-browse", &provider.id),
                    None,
                    "Browse",
                    is_browsing,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_browse_provider_collections(pid_browse.clone(), cx);
                })),
            );
        }
        let wave_ready = provider_personal_wave_ready(provider);
        if wave_ready {
            let pid_wave = provider.id.clone();
            let running = self
                .state
                .sources
                .remote
                .station
                .as_ref()
                .is_some_and(|s| s.provider == provider.id && s.seed.is_none());
            actions = actions.child(
                ghost_button(
                    provider_el_id("src-wave", &provider.id),
                    Some(Icon::Wave),
                    "My wave",
                    running,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_start_station(pid_wave.clone(), None, "My wave".to_owned(), cx);
                })),
            );
        }
        if has_wizard(provider) {
            return self
                .append_wizard_actions(actions, provider, tokens, cx)
                .into_any_element();
        }
        if provider.auth_kind.requires_account() {
            if provider.account_linked {
                if provider.health_state == ProviderHealthState::AuthExpired {
                    let pid_relogin = provider.id.clone();
                    actions = actions.child(
                        ghost_button(
                            provider_el_id("src-relogin", &provider.id),
                            None,
                            "Re-login",
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_begin_provider_link(pid_relogin.clone(), cx);
                        })),
                    );
                }
                actions = actions.child(
                    ghost_button(
                        provider_el_id("src-unlink", &provider.id),
                        None,
                        "Disconnect",
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_unlink_provider(pid_auth.clone(), cx);
                    })),
                );
            } else {
                actions = actions.child(
                    ghost_button(
                        provider_el_id("src-link", &provider.id),
                        None,
                        "Connect",
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_begin_provider_link(pid_auth.clone(), cx);
                    })),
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
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );

        let typed = self.state.sources.has_typed_library(&provider_id);
        let section = if let Some((_, title)) = &self.state.sources.selected_collection {
            self.render_collection_detail(
                &provider_id,
                &display_name,
                title,
                show_loading_hint,
                tokens,
                cx,
            )
        } else if typed {
            self.render_library_body(&provider_id, show_loading_hint, tokens, cx)
        } else {
            self.render_collection_list(&provider_id, show_loading_hint, tokens, cx)
        };
        let body = motion_wrap_flow(section, sample, veil_bg, 8.0);
        if !typed {
            return Some(body);
        }
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(self.render_library_tabs(tokens, cx))
                .child(body)
                .into_any_element(),
        )
    }
}
