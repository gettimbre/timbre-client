//! Static Phase Wave brand mark, the app icon's two strokes drawn as tinted
//! SVG layers so they follow the theme ink and accent.

use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{Div, div, prelude::*};

const ECHO_OPACITY: f32 = 0.45;

pub(crate) fn brand_mark(size_px: f32, tokens: &ThemeTokens) -> Div {
    div()
        .relative()
        .size(px(size_px))
        .flex_shrink_0()
        .child(
            icon(Icon::BrandWave, size_px, tokens.ink_primary)
                .absolute()
                .top_0()
                .left_0(),
        )
        .child(
            icon(
                Icon::BrandWaveEcho,
                size_px,
                tokens.accent.opacity(ECHO_OPACITY),
            )
            .absolute()
            .top_0()
            .left_0(),
        )
}
