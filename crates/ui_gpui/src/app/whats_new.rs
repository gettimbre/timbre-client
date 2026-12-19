//! Dismissible "What's New" modal shown once after upgrading (or on demand
//! from Settings -> Updates) plus compact bullet-list rendering shared with
//! the update banner and Settings -> Updates section.

use crate::app::TimbreApp;
use crate::app::widgets::popover_shadow;
use crate::app::widgets_buttons::primary_button;
use crate::app::widgets_links::link;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{Context, FontWeight, MouseButton, SharedString, div, prelude::*};
use timbre_edge_update::policy::releases_page;

/// Render up to `limit` crisp bullet items in compact body typography.
pub(crate) fn changelog_bullets(
    bullets: &[String],
    limit: usize,
    tokens: &ThemeTokens,
) -> gpui::Div {
    let mut list = div().flex().flex_col().gap(px(4.0));
    for item in bullets.iter().take(limit) {
        list = list.child(
            div()
                .flex()
                .items_start()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(tokens.ink_secondary)
                .child(div().text_color(tokens.accent).child("-"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(SharedString::from(item.clone())),
                ),
        );
    }
    list
}

impl TimbreApp {
    pub(crate) fn render_whats_new_modal(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let version = self
            .updates
            .status
            .whats_new_version
            .as_deref()
            .unwrap_or(self.updates.status.current.as_str());
        let notes = &self.updates.status.whats_new_notes;
        let url = format!("{}/tag/v{version}", releases_page().trim_end_matches('/'));

        div()
            .id("whats-new-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.62))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.action_dismiss_whats_new(cx)),
            )
            .child(
                div()
                    .id("whats-new-card")
                    .w(px(460.0))
                    .max_w(px(520.0))
                    .p(px(20.0))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(tokens.surface_line)
                    .bg(tokens.pane_popover)
                    .shadow(popover_shadow(self.state.theme))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_primary)
                                    .child(format!("What's New in v{version}")),
                            )
                            .child(link(
                                "whats-new-releases",
                                "Release notes",
                                &url,
                                11.5,
                                tokens,
                            )),
                    )
                    .child(if notes.is_empty() {
                        div().text_xs().text_color(tokens.ink_secondary).child(
                            "Timbre has been updated with stability and polish improvements.",
                        )
                    } else {
                        changelog_bullets(notes, 6, tokens)
                    })
                    .child(
                        div().pt(px(4.0)).flex().justify_end().child(
                            primary_button("whats-new-got-it", "Got it", tokens)
                                .h(px(32.0))
                                .px(px(16.0))
                                .text_xs()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.action_dismiss_whats_new(cx);
                                })),
                        ),
                    ),
            )
    }
}
