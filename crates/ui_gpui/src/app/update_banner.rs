//! Quiet top-right card announcing a new desktop release (and, for admins,
//! a newer server or plugin release) with a per-version `Hide`.

use crate::app::TimbreApp;
use crate::app::settings_updates::{command_row, hint_block};
use crate::app::whats_new::changelog_bullets;
use crate::app::widgets::popover_shadow;
use crate::app::widgets_buttons::{ghost_button, primary_button};
use crate::app::widgets_links::link;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{Context, FontWeight, MouseButton, div, prelude::*};
use timbre_edge_update::policy::releases_page;

impl TimbreApp {
    fn render_update_banner_actions(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let ui = &self.updates;
        let status = &ui.status;
        let mut actions = div().flex_shrink_0().flex().items_center().gap(px(6.0));
        if status.banner_visible() && status.can_self_update() {
            let label = if ui.installing {
                "Updating..."
            } else {
                "Update & Restart"
            };
            actions = actions.child(
                primary_button("upd-banner-install", label, tokens)
                    .h(px(30.0))
                    .px(px(12.0))
                    .text_xs()
                    .on_click(cx.listener(|this, _, _, cx| this.action_update_install(cx))),
            );
        }
        actions.child(
            ghost_button(
                "upd-banner-hide",
                None,
                "Hide for this version",
                false,
                tokens,
            )
            .h(px(30.0))
            .on_click(cx.listener(|this, _, _, cx| this.action_update_dismiss(cx))),
        )
    }

    pub(crate) fn render_update_banner(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui = &self.updates;
        let status = &ui.status;
        let mut body = div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(6.0));
        if status.banner_visible()
            && let Some(latest) = &status.latest
        {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .whitespace_nowrap()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(format!("Timbre {latest} is available")),
                    )
                    .child(link(
                        "upd-banner-notes-link",
                        "Release notes",
                        status.release_url.as_deref().unwrap_or(&releases_page()),
                        11.0,
                        tokens,
                    )),
            );
            if !status.release_notes.is_empty() {
                body = body.child(changelog_bullets(&status.release_notes, 3, tokens));
            }
            if let Some(command) = &status.command {
                body = body.child(command_row(
                    "upd-banner-copy",
                    command,
                    ui.copied.as_deref() == Some(command.as_str()),
                    tokens,
                    cx,
                ));
            } else if let Some(hint) = &status.hint {
                body = body.child(hint_block("upd-banner-releases", hint, tokens));
            } else if let Some(note) = &ui.note {
                body = body.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.ink_secondary)
                        .child(note.clone()),
                );
            }
        }
        for (idx, line) in ui.server_lines.iter().enumerate() {
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_secondary)
                        .child(format!(
                            "{} {} is available on the server",
                            line.label, line.latest
                        )),
                )
                .child(command_row(
                    ("upd-banner-srv", idx),
                    line.command,
                    ui.copied.as_deref() == Some(line.command),
                    tokens,
                    cx,
                ));
        }

        let actions = self.render_update_banner_actions(tokens, cx);

        div()
            .id("update-banner")
            .occlude()
            .absolute()
            .top(px(52.0))
            .right(px(20.0))
            .w(px(470.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(tokens.surface_line)
            .bg(tokens.pane_popover)
            .shadow(popover_shadow(self.state.theme))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(body)
            .child(actions)
    }
}
