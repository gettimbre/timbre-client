//! `Updates` section of the Settings popover: running version, daily
//! auto-check switch, `Check now`, and either `Update & Restart` or the
//! package manager's command with `Copy`; admins also see server lines.

use crate::app::TimbreApp;
use crate::app::settings::{section_label, segment_item, segmented_track};
use crate::app::whats_new::changelog_bullets;
use crate::app::widgets_buttons::{ghost_button, primary_button};
use crate::app::widgets_links::link;
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, ElementId, FontWeight, SharedString, div, prelude::*};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_edge_update::policy::releases_page;

fn checked_ago(checked_at: u64) -> String {
    if checked_at == 0 {
        return "Not checked yet".to_owned();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let secs = now.saturating_sub(checked_at);
    match secs {
        0..60 => "Checked just now".to_owned(),
        60..3_600 => format!("Checked {} min ago", secs / 60),
        3_600..86_400 => format!("Checked {} h ago", secs / 3_600),
        _ => format!("Checked {} d ago", secs / 86_400),
    }
}

/// Advice for a managed install without a command, plus the releases page.
pub(super) fn hint_block(id: impl Into<ElementId>, hint: &str, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_secondary)
                .child(SharedString::from(hint.to_owned())),
        )
        .child(link(id, "Releases page", &releases_page(), 11.0, tokens))
}

/// Command text in a mono chip with a `Copy` action next to it.
pub(super) fn command_row(
    id: impl Into<ElementId> + Clone,
    command: &str,
    copied: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> gpui::Div {
    let owned = command.to_owned();
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .bg(tokens.control_fill)
                .flex()
                .items_center()
                .overflow_hidden()
                .font_family("Cascadia Mono")
                .text_size(px(11.0))
                .text_color(tokens.ink_primary)
                .child(SharedString::from(owned.clone())),
        )
        .child(
            ghost_button(
                id,
                copied.then_some(Icon::Check),
                if copied { "Copied" } else { "Copy" },
                false,
                tokens,
            )
            .h(px(30.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_update_copy(owned.clone(), cx);
            })),
        )
}

impl TimbreApp {
    fn render_update_version_row(&self, tokens: &ThemeTokens) -> gpui::Div {
        let status = &self.updates.status;
        let headline = match (&status.latest, status.available()) {
            (Some(latest), true) => format!("Version {latest} is available"),
            _ => checked_ago(status.checked_at),
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_primary)
                    .child(format!("Timbre {}", status.current)),
            )
            .child(
                div()
                    .text_color(if status.available() {
                        tokens.accent
                    } else {
                        tokens.ink_faint
                    })
                    .child(headline),
            )
    }

    fn render_update_auto_row(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let status = &self.updates.status;
        if status.env_disabled {
            return div()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .child("Automatic checks are off (TIMBRE_NO_UPDATE_CHECK)")
                .into_any_element();
        }
        let auto = status.auto_check;
        segmented_track(tokens)
            .child(
                segment_item(
                    ("set-upd-auto", 0usize),
                    "Check daily",
                    auto,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| this.action_update_set_auto(true, cx))),
            )
            .child(
                segment_item(
                    ("set-upd-auto", 1usize),
                    "Manual",
                    !auto,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| this.action_update_set_auto(false, cx))),
            )
            .into_any_element()
    }

    fn render_update_actions(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> gpui::Div {
        let ui = &self.updates;
        let status = &ui.status;
        let check_label = if ui.checking {
            "Checking..."
        } else {
            "Check now"
        };
        let mut actions = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                ghost_button(
                    "set-upd-check",
                    Some(Icon::Refresh),
                    check_label,
                    false,
                    tokens,
                )
                .h(px(30.0))
                .on_click(cx.listener(|this, _, _, cx| this.action_update_check_now(cx))),
            )
            .child(
                ghost_button("set-upd-whats-new", None, "What's New", false, tokens)
                    .h(px(30.0))
                    .on_click(cx.listener(|this, _, _, cx| this.action_open_whats_new(cx))),
            );
        if status.available() && status.can_self_update() {
            let label = if ui.installing {
                "Updating..."
            } else {
                "Update & Restart"
            };
            actions = actions.child(
                primary_button("set-upd-install", label, tokens)
                    .h(px(30.0))
                    .px(px(14.0))
                    .text_xs()
                    .on_click(cx.listener(|this, _, _, cx| this.action_update_install(cx))),
            );
        }
        actions
    }

    pub(crate) fn render_updates_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let version_row = self.render_update_version_row(tokens);
        let auto_row = self.render_update_auto_row(tokens, cx);
        let actions = self.render_update_actions(tokens, cx);
        let ui = &self.updates;
        let status = &ui.status;

        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(section_label("Updates", tokens))
            .child(version_row)
            .child(auto_row)
            .child(actions);
        if status.available() && !status.release_notes.is_empty() {
            let notes_url = status.release_url.clone().unwrap_or_else(releases_page);
            section = section
                .child(changelog_bullets(&status.release_notes, 4, tokens))
                .child(link(
                    "set-upd-notes-link",
                    "Full release notes",
                    &notes_url,
                    11.0,
                    tokens,
                ));
        }
        if status.available()
            && let (Some(command), Some(manager)) = (&status.command, &status.manager)
        {
            section = section
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_secondary)
                        .child(format!("Installed with {manager}; update it there:")),
                )
                .child(command_row(
                    "set-upd-copy",
                    command,
                    ui.copied.as_deref() == Some(command.as_str()),
                    tokens,
                    cx,
                ));
        } else if status.available()
            && let Some(hint) = &status.hint
        {
            section = section.child(hint_block("set-upd-releases", hint, tokens));
        }
        for (idx, line) in ui.server_lines.iter().enumerate() {
            section = section
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_secondary)
                        .child(format!(
                            "{} {} is available on the server:",
                            line.label, line.latest
                        )),
                )
                .child(command_row(
                    ("set-upd-srv", idx),
                    line.command,
                    ui.copied.as_deref() == Some(line.command),
                    tokens,
                    cx,
                ));
        }
        if let Some(note) = &ui.note {
            section = section.child(
                div()
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
                    .child(note.clone()),
            );
        }
        section.into_any_element()
    }
}
