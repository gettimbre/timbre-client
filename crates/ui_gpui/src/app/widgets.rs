//! De-boxed borderless UI controls, solid CTAs, underline text tabs,
//! coral favorite hearts, 3-bar micro-equalizer, and tabular numeric helper.

use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, BoxShadow, Div, FontFeatures, FontWeight, SharedString, div, hsla, point,
    prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::ThemeMode;

/// Apply OpenType `tnum` tabular figures so numeric columns and timers never jitter.
pub(crate) fn with_tnum<E: Styled>(mut el: E) -> E {
    el.text_style()
        .get_or_insert_with(Default::default)
        .font_features = Some(FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    el
}

/// Apply proportional flex grow weight for balanced multi-column tables.
pub(crate) fn flex_grow_weight<E: Styled>(mut el: E, weight: f32) -> E {
    el.style().flex_grow = Some(weight);
    el.style().flex_shrink = Some(1.0);
    el.style().flex_basis = Some(px(0.0).into());
    el
}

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

/// Solid primary CTA button (`8px` radius, `tokens.accent`, `tokens.on_accent`).
pub(crate) fn primary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(8.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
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
    id: impl Into<SharedString>,
    which: Icon,
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(36.0))
        .px(px(18.0))
        .rounded(px(8.0))
        .bg(tokens.accent)
        .hover(|s| s.opacity(0.90))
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
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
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
        .child(label.into())
}

/// Borderless secondary button leading with a crisp vector SVG icon.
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
        .child(icon(which, 14.0, fg))
        .child(label.into())
}

/// Borderless `36x36` square icon button (`8px` radius, `control_fill` at rest).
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
        .child(icon(which, 15.0, fg))
}

/// Borderless icon control (`32x32` or custom size, `8px` radius, `control_fill` on hover).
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
        .hover(|s| s.bg(tokens.control_fill))
        .child(icon(which, icon_px, fg))
}

/// Borderless text tab (`13px`) with a `16px x 2px` accent underline `4px` below when active.
pub(crate) fn text_tab(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<Div> {
    let fg = if selected {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    let weight = if selected {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    };
    let underline_bg = if selected {
        tokens.accent
    } else {
        gpui::transparent_black()
    };

    div()
        .id(id.into())
        .px(px(6.0))
        .pt(px(6.0))
        .pb(px(2.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .text_size(px(13.0))
        .font_weight(weight)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.ink_primary))
        .child(label.into())
        .child(
            div()
                .w(px(16.0))
                .h(px(2.0))
                .rounded(px(1.0))
                .bg(underline_bg),
        )
}

/// Elevation shadow for floating popovers, dialogs, and recovery toasts.
pub(crate) fn popover_shadow(theme: ThemeMode) -> Vec<BoxShadow> {
    if theme == ThemeMode::Light {
        vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, 0.16),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(32.0),
            spread_radius: px(0.0),
        }]
    } else {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.55),
                offset: point(px(0.0), px(16.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.35),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
            },
        ]
    }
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
