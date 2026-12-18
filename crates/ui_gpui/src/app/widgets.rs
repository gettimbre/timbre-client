//! Shared UI primitives: tabular figures, proportional flex columns, 3-bar
//! micro-equalizer, underline text tabs, shadows, section headings, and empty
//! stage labels. Button controls live in `widgets_buttons`.

pub(crate) use crate::app::widgets_buttons::{
    borderless_icon_button, favorite_icon_button, ghost_button, primary_button,
    primary_icon_button, secondary_button, secondary_icon_button, square_icon_button,
};

use crate::app::motion::TEXT_TAB_UNDERLINE_WIDTH_PX;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, BoxShadow, Div, ElementId, FontFeatures, FontWeight, SharedString, div, hsla,
    point, prelude::*,
};
use std::sync::Arc;
use timbre_client_kernel::ThemeMode;

/// Apply OpenType `tnum` tabular figures so numeric columns and timers never jitter.
pub(crate) fn with_tnum<E: Styled>(mut el: E) -> E {
    el.text_style().font_features = Some(FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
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
    render_equalizer_bars_colored(playing, tokens.accent)
}

/// 3-bar micro-equalizer painted with an explicit foreground color (used over
/// dark artwork scrims so Light mode never paints dark ink over black).
pub(crate) fn render_equalizer_bars_colored(playing: bool, color: gpui::Hsla) -> Div {
    if !playing {
        return div()
            .w(px(12.0))
            .h(px(13.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Play, 11.0, color));
    }
    div()
        .w(px(12.0))
        .h(px(13.0))
        .flex_shrink_0()
        .flex()
        .items_end()
        .justify_between()
        .child(div().w(px(2.5)).h(px(9.0)).rounded(px(1.5)).bg(color))
        .child(div().w(px(2.5)).h(px(13.0)).rounded(px(1.5)).bg(color))
        .child(div().w(px(2.5)).h(px(7.0)).rounded(px(1.5)).bg(color))
}

/// Borderless text tab (`13px`) with a `16px x 2px` accent underline `4px` below when active.
pub(crate) fn text_tab(
    id: impl Into<ElementId>,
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
        .id(id)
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
                .w(px(TEXT_TAB_UNDERLINE_WIDTH_PX))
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
            inset: false,
        }]
    } else {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.55),
                offset: point(px(0.0), px(16.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.35),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }
}

/// Sentence-case `17px` section heading shared across Artists, Favorites, and Search.
pub(crate) fn section_heading(label: &'static str, tokens: &ThemeTokens) -> Div {
    div()
        .text_size(px(17.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_primary)
        .child(label)
}

/// Vertical content section pairing a [`section_heading`] with a body element.
pub(crate) fn titled_section(
    label: &'static str,
    body: AnyElement,
    gap: f32,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .child(section_heading(label, tokens))
        .child(body)
        .into_any_element()
}

/// Centered empty-selection label for split-view detail panes and empty views.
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

/// Quiet `10.5px` inline metadata chip used for remote provider badges and
/// dynamic unavailability labels (`Unlinked`, `Offline`, `DRM`, `Removed`).
pub(crate) fn render_meta_chip(
    label: impl Into<SharedString>,
    muted_warn: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let (bg, border, fg) = if muted_warn {
        (
            tokens.heart_active.opacity(0.13),
            tokens.heart_active.opacity(0.28),
            tokens.heart_active,
        )
    } else {
        (tokens.control_fill, tokens.surface_line, tokens.ink_faint)
    };
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(5.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.into())
        .into_any_element()
}
