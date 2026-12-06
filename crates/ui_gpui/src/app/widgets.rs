//! Lumina Stage frosted glass widgets: two-stop satin CTA buttons,
//! frosted secondary controls, coral favorite icons, 3-bar micro-equalizer,
//! and segmented glass switches.

use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, BoxShadow, Div, FontWeight, SharedString, div, hsla, point, prelude::*, px,
};
use timbre_client_kernel::ThemeMode;

/// 3-bar micro-equalizer shown on active track rows and Queue Now Playing row.
/// Displays a crisp accent Play glyph while paused.
pub(crate) fn render_equalizer_bars(playing: bool, tokens: &ThemeTokens) -> Div {
    if !playing {
        return div()
            .w(px(12.0))
            .h(px(13.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Play, 11.0, tokens.accent));
    }
    div()
        .w(px(12.0))
        .h(px(13.0))
        .flex_shrink_0()
        .flex()
        .items_end()
        .justify_between()
        .child(
            div()
                .w(px(2.5))
                .h(px(9.0))
                .rounded(px(1.5))
                .bg(tokens.accent),
        )
        .child(
            div()
                .w(px(2.5))
                .h(px(13.0))
                .rounded(px(1.5))
                .bg(tokens.accent),
        )
        .child(
            div()
                .w(px(2.5))
                .h(px(7.0))
                .rounded(px(1.5))
                .bg(tokens.accent),
        )
}

/// Primary two-stop satin CTA button (`9px` radius, `cta_background`, `on_accent`).
pub(crate) fn primary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(9.0))
        .bg(tokens.cta_background())
        .hover(|s| s.opacity(0.92))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.on_accent)
        .cursor_pointer()
        .child(label.into())
}

/// Primary two-stop satin CTA button leading with a crisp vector SVG icon.
pub(crate) fn primary_icon_button(
    id: impl Into<SharedString>,
    which: Icon,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(9.0))
        .bg(tokens.cta_background())
        .hover(|s| s.opacity(0.92))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.on_accent)
        .cursor_pointer()
        .child(icon(which, 13.0, tokens.on_accent))
        .child(label.into())
}

/// Frosted glass secondary button (`9px` radius, subtle hairline border).
pub(crate) fn secondary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(36.0))
        .px(px(14.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(if active { tokens.line_hi } else { tokens.line })
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.pane_card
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
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(label.into())
}

/// Frosted glass secondary button leading with a crisp vector SVG icon.
pub(crate) fn secondary_icon_button(
    id: impl Into<SharedString>,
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
        .id(id.into())
        .h(px(36.0))
        .px(px(14.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(if active { tokens.line_hi } else { tokens.line })
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.pane_card
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(icon(which, 13.0, fg))
        .child(label.into())
}

/// Square frosted icon button (`36x36`, `9px` radius) for hero actions.
pub(crate) fn square_icon_button(
    id: impl Into<SharedString>,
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
        .id(id.into())
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink_0()
        .rounded(px(9.0))
        .border_1()
        .border_color(if active { tokens.line_hi } else { tokens.line })
        .bg(if active {
            tokens.active_fill
        } else {
            tokens.pane_card
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).border_color(tokens.line_hi))
        .child(icon(which, 15.0, fg))
}

/// Borderless icon control (`28x28` or custom size, `8px` radius).
pub(crate) fn borderless_icon_button(
    id: impl Into<SharedString>,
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
    id: impl Into<SharedString>,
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
    id: impl Into<SharedString>,
    which: Icon,
    icon_px: f32,
    box_px: f32,
    fg: gpui::Hsla,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .w(px(box_px))
        .h(px(box_px))
        .flex_shrink_0()
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill))
        .child(icon(which, icon_px, fg))
}

/// Small subtle format tag (`FLAC 24/48`) shown in Album Detail and Expand top-left.
pub(crate) fn format_tag_badge(tag: &str, tokens: &ThemeTokens) -> Div {
    div()
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_card)
        .flex()
        .items_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .child(tag.to_owned())
}

/// Segmented text control item inside an `8px` switch track.
pub(crate) fn segment_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(26.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if selected {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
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
        .hover(|s| s.text_color(tokens.ink_primary))
        .child(label.into())
}

/// Elevation shadow for floating popovers, dialogs, and recovery toasts.
pub(crate) fn popover_shadow(theme: ThemeMode) -> Vec<BoxShadow> {
    let alpha = if theme == ThemeMode::Light {
        0.16
    } else {
        0.52
    };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(12.0)),
        blur_radius: px(32.0),
        spread_radius: px(0.0),
    }]
}

/// Centered empty-selection label for split-view detail panes.
pub(crate) fn empty_stage(label: &'static str, tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(tokens.ink_faint)
        .child(label)
        .into_any_element()
}
