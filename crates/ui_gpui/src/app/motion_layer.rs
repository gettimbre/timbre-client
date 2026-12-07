//! Thin GPUI element helpers for applying sampled `EnterFrame` offsets and
//! conditionally bypassing `AnyView::cached` while an ancestor fades in.

use crate::app::motion::EnterFrame;
use gpui::{AnyElement, AnyView, Div, StyleRefinement, div, prelude::*, px};

/// Wrapper present on every frame (even at rest) so descendant element IDs and
/// scroll offsets keyed by them stay stable whether or not a transition runs.
pub(crate) fn enter_layer(frame: Option<EnterFrame>) -> Div {
    div().relative().when_some(frame, |d, f| {
        d.left(px(f.dx)).top(px(f.dy)).opacity(f.opacity)
    })
}

/// A cached view replays its last paint, including the ancestor opacity it was
/// painted under; render it uncached while an ancestor fades so static leaves
/// never get stuck at partial opacity.
pub(crate) fn cached_unless(view: AnyView, style: StyleRefinement, fading: bool) -> AnyElement {
    if fading {
        let mut host = div();
        *host.style() = style;
        host.child(view).into_any_element()
    } else {
        view.cached(style).into_any_element()
    }
}
