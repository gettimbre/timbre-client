//! Minimalist desktop tooltip pill view and `.tip(...)` helper for icon buttons.

use crate::app::widgets::popover_shadow;
use crate::scale::px;
use crate::theme::tokens_for;
use gpui::{
    Context, Div, FontWeight, IntoElement, Render, SharedString, Stateful, Window, div, hsla,
    prelude::*,
};
use timbre_client_kernel::ThemeMode;

struct TipView {
    label: SharedString,
    theme: ThemeMode,
}

impl Render for TipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.theme);
        let border = if self.theme == ThemeMode::Light {
            tokens.surface_line
        } else {
            hsla(0.0, 0.0, 1.0, 0.10)
        };
        div()
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(border)
            .shadow(popover_shadow(self.theme))
            .flex()
            .items_center()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(tokens.ink_primary)
            .whitespace_nowrap()
            .child(self.label.clone())
    }
}

/// Attach a concise minimalist hover tooltip pill to any stateful GPUI element.
pub(crate) trait TipExt: Sized {
    fn tip(self, label: impl Into<SharedString>, theme: ThemeMode) -> Self;
}

impl TipExt for Stateful<Div> {
    fn tip(self, label: impl Into<SharedString>, theme: ThemeMode) -> Self {
        let text: SharedString = label.into();
        self.tooltip(move |_window, cx| {
            let label = text.clone();
            cx.new(move |_| TipView { label, theme }).into()
        })
    }
}
