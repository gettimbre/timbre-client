//! Setup wizard pieces of `Route::Sources`: status badge, enable switch, and
//! the spring-revealed Configure section built from server `config_fields`.

use crate::app::TimbreApp;
use crate::app::sources::provider_el_id;
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, secondary_button, secondary_icon_button,
};
use crate::app::widgets_links::{linked_text, opens_link, url_link};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, Hsla, div, hsla, prelude::*};
use timbre_client_core::auth_flows::{SetupBadge, group_fields};
use timbre_client_kernel::{ConfigField, ConfigRequirement, ProviderHealth, ProviderStatus};

/// Whether the health pill adds anything to the setup badge. A source that is
/// ready or connected has finished starting, whatever the last probe said.
pub(crate) const fn shows_health_pill(badge: &SetupBadge, health: ProviderHealth) -> bool {
    match health {
        ProviderHealth::Degraded => true,
        ProviderHealth::Starting => !matches!(
            badge,
            SetupBadge::Starting | SetupBadge::Ready | SetupBadge::Connected(_)
        ),
        _ => false,
    }
}

/// `v1.2.3`, or `None` when the server does not know the version.
pub(crate) fn version_label(raw: &str) -> Option<String> {
    let version = raw.trim().trim_start_matches(['v', 'V']);
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| format!("v{version}"))
}

pub(crate) fn setup_badge_pill(badge: &SetupBadge, tokens: &ThemeTokens) -> AnyElement {
    let amber = hsla(0.11, 0.85, 0.56, 1.0);
    let green = hsla(0.39, 0.62, 0.48, 1.0);
    let color: Hsla = match badge {
        SetupBadge::Disabled => tokens.ink_faint,
        SetupBadge::Starting | SetupBadge::NeedsSetup | SetupBadge::PlaybackKeyMissing => amber,
        SetupBadge::Ready | SetupBadge::Connected(_) => green,
        SetupBadge::Error => tokens.heart_active,
    };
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
                .text_color(tokens.ink_secondary)
                .child(match badge {
                    SetupBadge::Connected(_) => "Connected".to_owned(),
                    other => other.label(),
                }),
        )
        .into_any_element()
}

/// Provider capabilities as one muted metadata line, such as `Search \u{b7} Collections`.
pub(crate) fn source_capabilities_line(
    provider: &ProviderStatus,
    tokens: &ThemeTokens,
) -> Option<AnyElement> {
    let parts: Vec<&str> = [
        (provider.supports_search, "Search"),
        (provider.supports_collections, "Collections"),
    ]
    .into_iter()
    .filter_map(|(on, label)| on.then_some(label))
    .collect();
    (!parts.is_empty()).then(|| {
        div()
            .text_size(px(11.5))
            .text_color(tokens.ink_faint)
            .child(parts.join(" \u{b7} "))
            .into_any_element()
    })
}

pub(crate) fn enable_switch(
    provider_id: &str,
    on: bool,
    busy: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let (track, line, knob) = if on {
        (
            tokens.accent.opacity(0.22),
            tokens.accent.opacity(0.30),
            tokens.accent,
        )
    } else {
        (
            gpui::transparent_black(),
            tokens.surface_line,
            tokens.ink_faint,
        )
    };
    div()
        .id(provider_el_id("src-enable", provider_id))
        .w(px(30.0))
        .h(px(18.0))
        .flex_shrink_0()
        .rounded(px(9.0))
        .bg(track)
        .border_1()
        .border_color(line)
        .flex()
        .items_center()
        .when(on, gpui::Styled::justify_end)
        .px(px(2.0))
        .when(busy, |d| d.opacity(0.55))
        .when(!busy, gpui::Styled::cursor_pointer)
        .child(div().w(px(12.0)).h(px(12.0)).rounded(px(6.0)).bg(knob))
}

fn group_title(req: ConfigRequirement) -> &'static str {
    match req {
        ConfigRequirement::Required => "Required",
        ConfigRequirement::Playback => "Needed for playback",
        ConfigRequirement::Optional => "Optional",
    }
}

impl TimbreApp {
    pub(crate) fn render_configure_section(
        &self,
        provider: &ProviderStatus,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let setup = &self.state.sources.setup;
        let groups = group_fields(&provider.setup.config_fields);
        let mut body = div().w_full().flex().flex_col().gap(px(16.0));
        if groups.is_empty() {
            body = body.child(
                div()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_faint)
                    .child("This source declares no settings yet. Enable it once so it can describe them."),
            );
        }
        let mut field_idx = 0_usize;
        for (req, fields) in groups {
            let mut col = div().flex().flex_col().gap(px(12.0)).child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_faint)
                    .child(group_title(req).to_uppercase()),
            );
            for field in fields {
                col = col.child(self.render_config_field(field_idx, field, tokens, cx));
                field_idx += 1;
            }
            body = body.child(col);
        }
        let saving = setup.saving;
        let mut save = primary_button(
            "setup-save",
            if saving { "Saving..." } else { "Save & Reload" },
            tokens,
        );
        save = if saving {
            save.opacity(0.6).cursor_default()
        } else {
            save.on_click(cx.listener(|this, _, _, cx| this.action_save_provider_config(cx)))
        };
        let pid_close = provider.id.clone();
        div()
            .w_full()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(tokens.surface_line)
            .shadow(popover_shadow(self.state.theme))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(format!("Configure {}", provider.display_name)),
                    )
                    .child(
                        borderless_icon_button(
                            "setup-close",
                            Icon::Close,
                            13.0,
                            28.0,
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.action_toggle_configure(pid_close.clone(), window, cx);
                            },
                        )),
                    ),
            )
            .child(body)
            .when_some(setup.config_error.clone(), |col, err| {
                col.child(inline_note("cfg-err", &err, true, tokens))
            })
            .when_some(setup.config_notice.clone(), |col, note| {
                col.child(inline_note("cfg-note", &note, false, tokens))
            })
            .child(
                div().flex().items_center().gap(px(8.0)).child(save).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.ink_faint)
                        .child("Secrets are sealed in the server vault and never shown again."),
                ),
            )
            .into_any_element()
    }

    fn render_config_field(
        &self,
        idx: usize,
        field: &ConfigField,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self
            .setup_inputs
            .iter()
            .find(|(k, _)| *k == field.key)
            .map(|(_, i)| i.clone());
        let mut head = div().flex().items_center().gap(px(8.0)).child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.ink_primary)
                .child(field.label.clone()),
        );
        if field.is_set {
            head = head.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
                    .child(icon(Icon::Check, 11.0, tokens.ink_faint))
                    .child(if field.secret { "Configured" } else { "Set" }),
            );
        }
        let mut row = div().w_full().flex().items_center().gap(px(8.0));
        if let Some(input) = input {
            row = row.child(div().flex_1().min_w(px(0.0)).child(input));
        }
        if field.is_set {
            let key = field.key.clone();
            row = row.child(
                secondary_button(("setup-clear", idx), "Clear", false, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_reset_config_key(key.clone(), cx);
                    }),
                ),
            );
        }
        if let Some(url) = field.help_url.clone() {
            row = row.child(opens_link(
                secondary_icon_button(
                    ("setup-help", idx),
                    Icon::ArrowRight,
                    "Open Dashboard",
                    false,
                    tokens,
                ),
                &url,
            ));
            row = row.child(url_link(("setup-help-url", idx), &url, 12.0, tokens));
        }
        let mut col = div().w_full().flex().flex_col().gap(px(6.0)).child(head);
        if let Some(help) = field.help_text.clone() {
            col = col.child(linked_text(
                &format!("help-{}", field.key),
                &help,
                12.0,
                tokens.ink_secondary,
                tokens,
            ));
        }
        col = col.child(row);
        if !field.setup_steps.is_empty() {
            let mut steps = div().flex().flex_col().gap(px(3.0)).pl(px(2.0));
            for (n, step) in field.setup_steps.iter().take(10).enumerate() {
                steps = steps.child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .child(
                            div()
                                .w(px(14.0))
                                .text_color(tokens.ink_faint)
                                .child(format!("{}.", n + 1)),
                        )
                        .child(div().flex_1().min_w(px(0.0)).child(linked_text(
                            &format!("step-{}-{n}", field.key),
                            step,
                            12.0,
                            tokens.ink_secondary,
                            tokens,
                        ))),
                );
            }
            col = col.child(steps);
        }
        col.into_any_element()
    }
}

pub(crate) fn inline_note(
    scope: &str,
    text: &str,
    error: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let color = if error {
        tokens.heart_active
    } else {
        hsla(0.39, 0.62, 0.48, 1.0)
    };
    div()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .bg(color.opacity(0.11))
        .border_1()
        .border_color(color.opacity(0.28))
        .child(linked_text(
            scope,
            text,
            12.0,
            if error { color } else { tokens.ink_secondary },
            tokens,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{shows_health_pill, version_label};
    use timbre_client_core::auth_flows::SetupBadge;
    use timbre_client_kernel::ProviderHealth;

    #[test]
    fn unknown_versions_are_not_shown() {
        for raw in ["", "  ", "unknown", "vunknown", "dev", "-"] {
            assert_eq!(version_label(raw), None, "{raw:?}");
        }
        assert_eq!(version_label("0.1.6").as_deref(), Some("v0.1.6"));
        assert_eq!(version_label(" v0.1.6").as_deref(), Some("v0.1.6"));
    }

    #[test]
    fn starting_is_hidden_once_the_source_is_usable_or_already_badged() {
        let starting = ProviderHealth::Starting;
        assert!(!shows_health_pill(&SetupBadge::Starting, starting));
        assert!(!shows_health_pill(&SetupBadge::Ready, starting));
        assert!(shows_health_pill(&SetupBadge::NeedsSetup, starting));
        assert!(!shows_health_pill(
            &SetupBadge::Ready,
            ProviderHealth::Ready
        ));
        assert!(shows_health_pill(
            &SetupBadge::Ready,
            ProviderHealth::Degraded
        ));
    }
}
