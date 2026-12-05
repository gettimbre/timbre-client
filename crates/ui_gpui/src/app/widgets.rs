//! Flat matte Round 5 monochrome widgets: hardware buttons, borderless
//! vector icon controls, 3-bar micro-equalizer, and segmented tab switches.

use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, BoxShadow, Div, FontWeight, SharedString, div, hsla, point, prelude::*, px,
};
use timbre_client_kernel::ThemeMode;

/// 3-bar micro-equalizer shown on active track rows and Queue Now Playing row.
/// Freezes cleanly into flat resting bars when paused.
pub(crate) fn render_equalizer_bars(playing: bool, tokens: &ThemeTokens) -> Div {
    let (h0, h1, h2) = if playing {
        (9.0_f32, 13.0_f32, 7.0_f32)
    } else {
        (3.5_f32, 3.5_f32, 3.5_f32)
    };
    let color = if playing {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    div()
        .w(px(12.0))
        .h(px(13.0))
        .flex_shrink_0()
        .flex()
        .items_end()
        .justify_between()
        .child(div().w(px(2.5)).h(px(h0)).rounded(px(0.5)).bg(color))
        .child(div().w(px(2.5)).h(px(h1)).rounded(px(0.5)).bg(color))
        .child(div().w(px(2.5)).h(px(h2)).rounded(px(0.5)).bg(color))
}

/// Flat matte primary monochrome button (`4px` radius, solid `accent` / `on_accent`).
pub(crate) fn primary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(34.0))
        .px(px(16.0))
        .rounded(px(4.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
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

/// Flat matte primary monochrome button leading with a crisp vector SVG icon.
pub(crate) fn primary_icon_button(
    id: impl Into<SharedString>,
    which: Icon,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(34.0))
        .px(px(16.0))
        .rounded(px(4.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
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

/// Flat matte secondary monochrome button (`4px` radius, `1px solid line`, translucent fill).
pub(crate) fn secondary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(34.0))
        .px(px(12.0))
        .rounded(px(4.0))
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
        .gap(px(6.0))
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

/// Flat matte secondary monochrome button leading with a crisp vector SVG icon.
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
        .h(px(34.0))
        .px(px(12.0))
        .rounded(px(4.0))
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
        .gap(px(6.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(icon(which, 13.0, fg))
        .child(label.into())
}

/// Square hairline icon button (`34x34`, `4px` radius) for hero actions.
pub(crate) fn square_icon_button(
    id: impl Into<SharedString>,
    which: Icon,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if active {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    div()
        .id(id.into())
        .w(px(34.0))
        .h(px(34.0))
        .flex_shrink_0()
        .rounded(px(4.0))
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

/// Borderless icon control (`28x28` or custom size, `2px` radius) matching Round 5 `.icon-btn`.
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
    div()
        .id(id.into())
        .w(px(box_px))
        .h(px(box_px))
        .flex_shrink_0()
        .rounded(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill))
        .child(icon(which, icon_px, fg))
}

/// Small subtle format tag (`FLAC 24/48`) shown only in Album Detail and Expand top-left.
pub(crate) fn format_tag_badge(tag: &str, tokens: &ThemeTokens) -> Div {
    div()
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_subtle)
        .flex()
        .items_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .child(tag.to_owned())
}

/// Segmented text control item with flat active fill inside a `2px` switch track.
pub(crate) fn segment_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(24.0))
        .px(px(12.0))
        .rounded(px(1.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if selected {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if selected {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        })
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.ink_primary))
        .child(label.into())
}

/// Segmented icon toggle item (`Split | Grid`) inside a `2px` switch track.
pub(crate) fn segment_icon_button(
    id: impl Into<SharedString>,
    which: Icon,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if selected {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    div()
        .id(id.into())
        .w(px(28.0))
        .h(px(24.0))
        .rounded(px(1.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if selected {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill))
        .child(icon(which, 14.0, fg))
}

/// Compact borderless theme selector pill (`Mono` / `Song` / `Light`).
pub(crate) fn theme_chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let active_fill = tokens.active_fill;
    let hover_fill = tokens.hover_fill;
    div()
        .id(id.into())
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(if selected {
            tokens.line_hi
        } else {
            gpui::transparent_black()
        })
        .bg(if selected {
            active_fill
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| {
            if selected {
                s.bg(active_fill)
            } else {
                s.bg(hover_fill)
            }
        })
        .flex()
        .items_center()
        .text_size(px(11.5))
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
        .child(label.into())
}

/// Crisp vertically-centered `2x18px` active indicator tick anchored flush on a row's left edge.
pub(crate) fn active_row_tick(row_height_px: f32, active: bool, tokens: &ThemeTokens) -> Div {
    let top_px = ((row_height_px - 18.0) * 0.5).max(0.0);
    div()
        .absolute()
        .left(px(0.0))
        .top(px(top_px))
        .w(px(2.0))
        .h(px(18.0))
        .rounded(px(1.0))
        .bg(if active {
            tokens.accent
        } else {
            gpui::transparent_black()
        })
}

/// Elevation shadow for floating popovers, dialogs, and recovery toasts.
pub(crate) fn popover_shadow(theme: ThemeMode) -> Vec<BoxShadow> {
    let alpha = if theme == ThemeMode::Light {
        0.18
    } else {
        0.55
    };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(10.0)),
        blur_radius: px(28.0),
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
