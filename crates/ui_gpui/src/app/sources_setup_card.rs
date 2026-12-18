//! Setup wizard additions to a provider card: Configure / Sign in / enable
//! switch actions, the card error line, and the spring-revealed panels below
//! the card.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::motion_wrap_flow;
use crate::app::sources::provider_el_id;
use crate::app::sources_setup::enable_switch;
use crate::app::widgets::ghost_button;
use crate::app::widgets_links::{has_link, linked_text};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, Div, FontWeight, div, hsla, prelude::*};
use std::time::Instant;
use timbre_client_core::auth_flows::{primary_hint, sign_in_label};
use timbre_client_core::source_notes::{provider_health_note, provider_health_pill_label};
use timbre_client_kernel::{ProviderHealthState, ProviderSetupState, ProviderStatus};

/// Compact, unobtrusive badge for circuit-breaker provider states
/// (`Auth expired`, `Rate-limited / Blocked`, `Degraded`).
pub(crate) fn provider_health_state_pill(
    state: ProviderHealthState,
    tokens: &ThemeTokens,
) -> Option<AnyElement> {
    let label = provider_health_pill_label(state)?;
    let color = match state {
        ProviderHealthState::AuthExpired => tokens.heart_active,
        ProviderHealthState::IpBlocked | ProviderHealthState::Degraded => {
            hsla(0.11, 0.85, 0.56, 1.0)
        }
        ProviderHealthState::Healthy => return None,
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .px(px(7.0))
            .py(px(2.0))
            .rounded(px(6.0))
            .bg(color.opacity(0.12))
            .child(div().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(color))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(label),
            )
            .into_any_element(),
    )
}

/// Whether the server described this provider for the setup wizard.
pub(crate) fn has_wizard(p: &ProviderStatus) -> bool {
    !p.setup.config_fields.is_empty()
        || !p.setup.auth_hints.is_empty()
        || !p.setup.enabled
        || matches!(
            p.setup.setup_state,
            ProviderSetupState::NeedsConfig
                | ProviderSetupState::Error
                | ProviderSetupState::Disabled
        )
}

impl TimbreApp {
    pub(crate) fn append_wizard_actions(
        &self,
        mut actions: Div,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let setup = &self.state.sources.setup;
        let manage = setup.may_manage(&provider.id);
        let enabled = provider.setup.enabled;
        if enabled && manage && !provider.setup.config_fields.is_empty() {
            let open = setup.expanded.as_deref() == Some(&provider.id);
            let pid = provider.id.clone();
            actions = actions.child(
                ghost_button(
                    provider_el_id("src-config", &provider.id),
                    Some(Icon::Sliders),
                    "Configure",
                    open,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action_toggle_configure(pid.clone(), window, cx);
                })),
            );
        }
        let wants_account =
            provider.auth_kind.requires_account() || !provider.setup.auth_hints.is_empty();
        let flow_here = setup
            .flow
            .as_ref()
            .is_some_and(|f| f.provider_id == provider.id);
        if enabled && wants_account && !flow_here {
            let pid = provider.id.clone();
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
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.action_start_sign_in(pid_relogin.clone(), None, window, cx);
                            },
                        )),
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
                        this.action_unlink_provider(pid.clone(), cx);
                    })),
                );
            } else {
                let label =
                    primary_hint(&provider.setup.auth_hints).map_or("Connect", sign_in_label);
                actions = actions.child(
                    ghost_button(
                        provider_el_id("src-signin", &provider.id),
                        None,
                        label,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_start_sign_in(pid.clone(), None, window, cx);
                    })),
                );
            }
        }
        if manage {
            let busy = setup.toggling.contains(&provider.id);
            let pid = provider.id.clone();
            let mut switch = enable_switch(&provider.id, enabled, busy, tokens);
            if !busy {
                switch = switch.on_click(cx.listener(move |this, _, _, cx| {
                    this.action_toggle_provider_enabled(pid.clone(), cx);
                }));
            }
            actions = actions.child(switch);
        }
        actions
    }

    pub(crate) fn setup_card_note(
        &self,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
    ) -> Option<AnyElement> {
        let card_error = self
            .state
            .sources
            .setup
            .card_error
            .as_ref()
            .filter(|(id, _)| *id == provider.id)
            .map(|(_, msg)| msg.clone());
        let error_text = card_error.or_else(|| provider.setup.last_error.clone());
        let (text, color) = if let Some(err) = error_text {
            (err, tokens.heart_active)
        } else {
            let note = provider_health_note(provider)?;
            let tone = if provider.health_state == ProviderHealthState::AuthExpired {
                tokens.heart_active
            } else {
                hsla(0.11, 0.85, 0.56, 1.0)
            };
            (note, tone)
        };
        if has_link(&text) {
            let scope = format!("card-err-{}", provider.id);
            return Some(linked_text(&scope, &text, 11.5, color, tokens));
        }
        Some(
            div()
                .min_w(px(0.0))
                .text_size(px(11.5))
                .text_color(color)
                .child_ellipsis(text)
                .into_any_element(),
        )
    }

    pub(crate) fn push_setup_panels(
        &mut self,
        mut col: Div,
        provider: &ProviderStatus,
        now: Instant,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.state.sources.setup.expanded.as_deref() == Some(&provider.id) {
            let sample = self.state.sources.setup.configure_motion.sample(now);
            let veil: Background = sample.map_or_else(
                || gpui::transparent_black().into(),
                |(_, alpha)| tokens.veil.opacity(alpha).into(),
            );
            let section = self.render_configure_section(provider, tokens, cx);
            col = col.child(motion_wrap_flow(section, sample, veil, 12.0));
        }
        let flow = self
            .state
            .sources
            .setup
            .flow
            .clone()
            .filter(|f| f.provider_id == provider.id);
        if let Some(flow) = flow {
            let sample = self.state.sources.setup.flow_motion.sample(now);
            let veil: Background = sample.map_or_else(
                || gpui::transparent_black().into(),
                |(_, alpha)| tokens.veil.opacity(alpha).into(),
            );
            let card = self.render_auth_flow_card(&flow, now, tokens, cx);
            col = col.child(motion_wrap_flow(card, sample, veil, 12.0));
        }
        col
    }
}
