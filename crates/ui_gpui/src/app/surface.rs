//! Single raised rounded content card (`content_surface`) and standard
//! page headers (`56px` default, `64px` gallery) sitting inside the card over
//! the ambient Acrylic shell.

use crate::app::widgets::with_tnum;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, BoxShadow, FontWeight, Hsla, div, hsla, linear_color_stop, linear_gradient, point,
    prelude::*, px,
};
use timbre_client_kernel::ThemeMode;

/// Raised `12px`-rounded content card with a single `surface_line` hairline,
/// Light-mode elevation shadow, and optional constant-alpha vertical Aura wash.
pub(crate) fn content_surface(
    child: AnyElement,
    wash_top: Option<Hsla>,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> AnyElement {
    let mut card = div()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .rounded(px(12.0))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.surface_line);

    if theme == ThemeMode::Light {
        card = card.shadow(vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.06),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.06),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
            },
        ]);
    } else {
        card = card.shadow(vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.25),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.30),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(30.0),
                spread_radius: px(0.0),
            },
        ]);
    }

    let filled = match wash_top {
        Some(top) => card.bg(linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(tokens.surface, 0.60),
        )),
        None => card.bg(tokens.surface),
    };

    filled.child(child).into_any_element()
}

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
                        .font_weight(FontWeight::BOLD)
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
