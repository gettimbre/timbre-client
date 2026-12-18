//! `Autoplay` segmented setting row inside the Settings popover.

use crate::app::TimbreApp;
use crate::app::settings::{section_label, segment_item, segmented_track};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, div, prelude::*};

impl TimbreApp {
    pub(crate) fn render_autoplay_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.state.sources.remote.autoplay.enabled;
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(section_label("Autoplay", tokens))
            .child(
                segmented_track(tokens)
                    .child(
                        segment_item(("set-autoplay", 0usize), "On", on, self.state.theme, tokens)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_set_autoplay(true, cx);
                            })),
                    )
                    .child(
                        segment_item(
                            ("set-autoplay", 1usize),
                            "Off",
                            !on,
                            self.state.theme,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.action_set_autoplay(false, cx);
                        })),
                    ),
            )
            .into_any_element()
    }
}
