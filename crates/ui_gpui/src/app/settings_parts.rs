//! Segmented switch and section label shared by the Settings sections.

use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{BoxShadow, ElementId, FontWeight, SharedString, div, hsla, point, prelude::*};
use timbre_client_kernel::ThemeMode;

pub(super) fn segmented_track(tokens: &ThemeTokens) -> gpui::Div {
    div()
        .w_full()
        .p(px(2.0))
        .rounded(px(8.0))
        .bg(tokens.control_fill)
        .flex()
        .items_center()
        .gap(px(2.0))
}

pub(super) fn segment_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let mut item = div()
        .id(id)
        .flex_1()
        .h(px(28.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if selected {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        })
        .cursor_pointer()
        .child(label.into());

    if selected {
        if theme == ThemeMode::Light {
            item = item.bg(gpui::white()).shadow(vec![BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.08),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
                spread_radius: px(0.0),
                inset: false,
            }]);
        } else {
            item = item.bg(hsla(0.0, 0.0, 1.0, 0.12));
        }
        item
    } else {
        item.hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
    }
}

pub(super) fn section_label(title: &'static str, tokens: &ThemeTokens) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_secondary)
        .child(title)
}
