//! Translucent glass content card (`content_surface`) and standard page
//! headers (`56px` default, `64px` gallery) sitting inside the card over the
//! ambient Acrylic shell.

use crate::app::widgets::with_tnum;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, FontWeight, Hsla, div, linear_color_stop, linear_gradient, prelude::*};

/// `14px`-rounded translucent glass card with a single `surface_line` hairline
/// and a faint top highlight, or an optional constant-alpha vertical Aura wash.
/// No drop shadow: under a translucent fill it would read as a grey smudge.
pub(crate) fn content_surface(
    child: AnyElement,
    wash_top: Option<Hsla>,
    tokens: &ThemeTokens,
) -> AnyElement {
    let card = div()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .rounded(px(CARD_RADIUS_PX))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.surface_line)
        .relative();
    let top = wash_top.unwrap_or(tokens.surface_hi);
    card.bg(linear_gradient(
        180.0,
        linear_color_stop(top, 0.0),
        linear_color_stop(tokens.surface, if wash_top.is_some() { 0.60 } else { 0.22 }),
    ))
    .child(child)
    .child(specular_edge(tokens))
    .into_any_element()
}

/// 1px highlight along the top edge of a glass surface, brightest at the
/// center and fading out before the rounded corners. The parent must be
/// `relative`.
pub(crate) fn specular_edge(tokens: &ThemeTokens) -> AnyElement {
    let clear = Hsla {
        a: 0.0,
        ..tokens.specular
    };
    div()
        .absolute()
        .top_0()
        .left(px(CARD_RADIUS_PX))
        .right(px(CARD_RADIUS_PX))
        .h(px(1.0))
        .flex()
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(clear, 0.0),
            linear_color_stop(tokens.specular, 1.0),
        )))
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(tokens.specular, 0.0),
            linear_color_stop(clear, 1.0),
        )))
        .into_any_element()
}

/// Bottom padding at the end of every scrolling page so the last row clears
/// the card edge and the floating player bar below it.
pub(crate) const SCROLL_END_PAD_PX: f32 = 44.0;

/// Corner radius shared by the content card and the floating player bar.
pub(crate) const CARD_RADIUS_PX: f32 = 14.0;

/// Standard `56px` page header placed inside the content card.
pub(crate) fn card_page_header(
    title: &'static str,
    count: Option<String>,
    right_slot: Option<AnyElement>,
    tokens: &ThemeTokens,
) -> AnyElement {
    card_page_header_tall(title, count, right_slot, 56.0, tokens)
}

/// Configurable-height page header placed inside the content card (`24px` bold +
/// optional `12px` tabular count and right-aligned controls).
pub(crate) fn card_page_header_tall(
    title: &'static str,
    count: Option<String>,
    right_slot: Option<AnyElement>,
    height_px: f32,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .w_full()
        .min_h(px(height_px))
        .px(px(24.0))
        .py(px(10.0))
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(16.0))
        .gap_y(px(8.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(24.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_primary)
                        .child(title),
                )
                .when_some(count, |row, count_text| {
                    row.child(
                        with_tnum(div().text_size(px(12.0)).text_color(tokens.ink_faint))
                            .child(count_text),
                    )
                }),
        )
        .when_some(right_slot, gpui::ParentElement::child)
        .into_any_element()
}
