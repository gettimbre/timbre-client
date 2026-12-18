//! De-boxed borderless button controls, solid accent CTAs, square icon
//! controls, and coral favorite hearts.

use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{Div, ElementId, FontWeight, SharedString, div, prelude::*};

/// Solid primary CTA button (`8px` radius, `tokens.accent`, `tokens.on_accent`).
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(8.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
        .active(|s| s.opacity(0.78))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.on_accent)
        .cursor_pointer()
        .child(label.into())
}

/// Solid primary CTA button leading with a crisp vector SVG icon.
pub(crate) fn primary_icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(8.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
        .active(|s| s.opacity(0.78))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.on_accent)
        .cursor_pointer()
        .child(icon(which, 13.0, tokens.on_accent))
        .child(label.into())
}

/// Borderless secondary button (`8px` radius, `control_fill` at rest).
pub(crate) fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(36.0))
        .px(px(14.0))
        .rounded(px(8.0))
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.control_fill
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        })
        .cursor_pointer()
        .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
        .active(|s| s.opacity(0.82))
        .child(label.into())
}

/// Borderless secondary button leading with a crisp vector SVG icon.
pub(crate) fn secondary_icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if active {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    div()
        .id(id)
        .h(px(36.0))
        .px(px(14.0))
        .rounded(px(8.0))
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.control_fill
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.active_fill).text_color(tokens.ink_primary))
        .active(|s| s.opacity(0.82))
        .child(icon(which, 14.0, fg))
        .child(label.into())
}

/// Transparent hairline button with an optional leading icon; the quietest
/// action tier, used where a row of actions should not compete.
pub(crate) fn ghost_button(
    id: impl Into<ElementId>,
    which: Option<Icon>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if active {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    div()
        .id(id)
        .h(px(32.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(tokens.surface_line)
        .when(active, |d| d.bg(tokens.active_fill))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .active(|s| s.opacity(0.82))
        .when_some(which, |d, which| d.child(icon(which, 13.0, fg)))
        .child(label.into())
}

/// Borderless `36x36` square icon button (`8px` radius, `control_fill` at rest).
pub(crate) fn square_icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let is_heart = matches!(which, Icon::Heart | Icon::HeartFill);
    let fg = if active && is_heart {
        tokens.heart_active
    } else if active {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    div()
        .id(id)
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink_0()
        .rounded(px(8.0))
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.control_fill
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.active_fill))
        .active(|s| s.opacity(0.82))
        .child(icon(which, 15.0, fg))
}

/// Borderless icon control (`32x32` or custom size, `8px` radius, `control_fill` on hover).
pub(crate) fn borderless_icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    icon_px: f32,
    box_px: f32,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if active {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    borderless_icon_button_colored(id, which, icon_px, box_px, fg, tokens)
}

/// Borderless favorite heart icon control tinted with muted coral when starred.
pub(crate) fn favorite_icon_button(
    id: impl Into<ElementId>,
    starred: bool,
    icon_px: f32,
    box_px: f32,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let which = if starred {
        Icon::HeartFill
    } else {
        Icon::Heart
    };
    let fg = if starred {
        tokens.heart_active
    } else {
        tokens.ink_faint
    };
    borderless_icon_button_colored(id, which, icon_px, box_px, fg, tokens)
}

fn borderless_icon_button_colored(
    id: impl Into<ElementId>,
    which: Icon,
    icon_px: f32,
    box_px: f32,
    fg: gpui::Hsla,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w(px(box_px))
        .h(px(box_px))
        .flex_shrink_0()
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.control_fill))
        .active(|s| s.bg(tokens.active_fill).opacity(0.85))
        .child(icon(which, icon_px, fg))
}
