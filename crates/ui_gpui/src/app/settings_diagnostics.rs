//! `Interface scale` and `Diagnostics` sections of the Settings popover.

use crate::app::TimbreApp;
use crate::app::actions_diagnostics::REPORT_CONTENTS;
use crate::app::settings::{section_label, segment_item, segmented_track};
use crate::app::widgets_buttons::ghost_button;
use crate::app::widgets_links::link;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, div, prelude::*};
use timbre_client_core::UiScale;

impl TimbreApp {
    pub(crate) fn render_scale_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut track = segmented_track(tokens);
        for (idx, step) in UiScale::STEPS.into_iter().enumerate() {
            track = track.child(
                segment_item(
                    ("set-scale", idx),
                    format!("{}%", step.percent()),
                    self.state.ui_scale == step,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_ui_scale(step, cx);
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(section_label("Interface scale", tokens))
            .child(track)
            .into_any_element()
    }

    pub(crate) fn render_diagnostics_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.state.auto_report == Some(true);
        let copy_label = if self.state.recovery.collecting_diagnostics {
            "Collecting..."
        } else {
            "Copy Diagnostics"
        };
        let export_label = if self.state.recovery.collecting_diagnostics {
            "Exporting..."
        } else {
            "Export Redacted Bug Report"
        };
        let mut switch = segmented_track(tokens);
        for (idx, (label, value)) in [("Off", false), ("On", true)].into_iter().enumerate() {
            switch = switch.child(
                segment_item(
                    ("set-auto-report", idx),
                    label,
                    enabled == value,
                    self.state.theme,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_auto_report(value, cx);
                })),
            );
        }
        let small = |text: String| {
            div()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(section_label("Diagnostics", tokens))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        ghost_button("set-open-logs", None, "Open Logs Folder", false, tokens)
                            .h(px(30.0))
                            .on_click(cx.listener(|this, _, _, cx| this.action_open_logs(cx))),
                    )
                    .child(
                        ghost_button("set-copy-diag", None, copy_label, false, tokens)
                            .h(px(30.0))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.action_copy_diagnostics(cx)),
                            ),
                    ),
            )
            .child(
                ghost_button("set-export-bug", None, export_label, false, tokens)
                    .h(px(30.0))
                    .on_click(cx.listener(|this, _, _, cx| this.action_export_bug_report(cx))),
            )
            .when_some(self.state.recovery.diagnostics_note.clone(), |el, note| {
                el.child(small(note))
            })
            .when_some(
                self.state.recovery.diagnostics_issue_url.clone(),
                |el, url| {
                    el.child(link(
                        "set-diag-issue-link",
                        "Open GitHub Issue",
                        &url,
                        11.0,
                        tokens,
                    ))
                },
            )
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.ink_primary)
                    .child("Auto-report crashes & playback errors"),
            )
            .child(switch)
            .child(small(REPORT_CONTENTS.to_owned()))
            .into_any_element()
    }
}
