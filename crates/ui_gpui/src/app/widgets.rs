//! Flat matte Round 5 monochrome widgets: deterministic album placeholders,
//! 3-bar micro-equalizer, hardware buttons, and segmented tab controls.

use crate::theme::ThemeTokens;
use gpui::{
    BoxShadow, Div, Hsla, RenderImage, Rgba, SharedString, div, img, point, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::Rgb;
use timbre_edge_palette::placeholder_for_album;

/// Convert an 8-bit `Rgb` triplet into GPUI `Hsla`.
pub(crate) fn rgb_hsla(rgb: Rgb, alpha: f32) -> Hsla {
    Rgba {
        r: f32::from(rgb.r) / 255.0,
        g: f32::from(rgb.g) / 255.0,
        b: f32::from(rgb.b) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
    .into()
}

/// Render cover artwork when loaded, or a calm deterministic architectural
/// placeholder keyed uniquely to `album_id` (never recycling other album art).
pub(crate) fn render_cover_box(
    art: Option<Arc<RenderImage>>,
    album_id: &str,
    size_px: f32,
    radius_px: f32,
    focal_shadow: bool,
    tokens: ThemeTokens,
) -> Div {
    let mut frame = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.line)
        .relative();

    if focal_shadow {
        frame = frame.shadow(vec![BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.36),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(28.0),
            spread_radius: px(0.0),
        }]);
    }

    if let Some(render_img) = art {
        return frame.child(
            img(render_img)
                .w(px(size_px))
                .h(px(size_px))
                .object_fit(gpui::ObjectFit::Cover),
        );
    }

    let ph = placeholder_for_album(album_id);
    let inner = (size_px * 0.42).max(12.0);
    let offset = (size_px - inner) * 0.5;
    let bar_h = (size_px * 0.08).max(2.0);
    let accent_y = match ph.motif {
        0 => size_px * 0.18,
        1 => size_px * 0.72,
        2 => size_px * 0.46,
        _ => size_px * 0.28,
    };

    frame
        .bg(rgb_hsla(ph.base, 1.0))
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(accent_y))
                .w(px(size_px))
                .h(px(bar_h))
                .bg(rgb_hsla(ph.accent, 0.65)),
        )
        .child(
            div()
                .absolute()
                .left(px(offset))
                .top(px(offset))
                .w(px(inner))
                .h(px(inner))
                .rounded(px(2.0))
                .border_1()
                .border_color(rgb_hsla(ph.line, 0.75)),
        )
}

/// 3-bar micro-equalizer shown on the active track row and Queue Now Playing row.
/// Freezes cleanly into flat resting bars when paused.
pub(crate) fn render_equalizer_bars(playing: bool, tokens: ThemeTokens) -> Div {
    let (h0, h1, h2) = if playing {
        (10.0_f32, 14.0_f32, 8.0_f32)
    } else {
        (4.0_f32, 4.0_f32, 4.0_f32)
    };
    let color = if playing {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    div()
        .w(px(14.0))
        .h(px(14.0))
        .flex()
        .items_end()
        .justify_between()
        .child(div().w(px(3.0)).h(px(h0)).rounded(px(1.0)).bg(color))
        .child(div().w(px(3.0)).h(px(h1)).rounded(px(1.0)).bg(color))
        .child(div().w(px(3.0)).h(px(h2)).rounded(px(1.0)).bg(color))
}

/// Flat matte primary monochrome button (`4px` radius, solid `accent` / `on_accent`).
pub(crate) fn primary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tokens: ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(32.0))
        .px(px(14.0))
        .rounded(px(4.0))
        .bg(tokens.accent)
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(tokens.on_accent)
        .cursor_pointer()
        .child(label.into())
}

/// Flat matte secondary monochrome button (`4px` radius, `1px solid line`, translucent fill).
pub(crate) fn secondary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    tokens: ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(32.0))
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
        .text_xs()
        .text_color(if active {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        })
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(label.into())
}

/// Small subtle format tag (`FLAC 24/48`) shown only in Album Detail and Expand top-left.
pub(crate) fn format_tag_badge(tag: &str, tokens: ThemeTokens) -> Div {
    div()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_card)
        .text_xs()
        .text_color(tokens.ink_secondary)
        .child(tag.to_owned())
}

/// Segmented control item with a crisp bottom indicator bar when selected.
pub(crate) fn segment_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    tokens: ThemeTokens,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(3.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .relative()
        .bg(if selected {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .text_xs()
        .text_color(if selected {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        })
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
        .child(label.into())
        .when(selected, |el| {
            el.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(6.0))
                    .right(px(6.0))
                    .h(px(2.0))
                    .bg(tokens.accent),
            )
        })
}
