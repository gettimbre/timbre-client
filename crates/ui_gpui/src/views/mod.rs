//! Isolated animating leaf views so `window.request_animation_frame()` never
//! forces static sibling chrome subtrees to rebuild or re-layout.

mod ambient_sphere;
mod lyrics;
mod scrubber_clock;

pub use ambient_sphere::{AmbientView, SphereView};
pub use lyrics::{LyricsView, empty_lyrics_engine};
pub(crate) use scrubber_clock::VolumeSliderView;
pub use scrubber_clock::{ClockLabelView, ScrubberView};

use gpui::{StyleRefinement, div, prelude::*, px};

pub(crate) fn cached_fill() -> StyleRefinement {
    div().size_full().style().clone()
}

pub(crate) fn cached_fixed(width: f32, height: f32) -> StyleRefinement {
    div().w(px(width)).h(px(height)).style().clone()
}

pub(crate) fn cached_fixed_w(width: f32) -> StyleRefinement {
    div().w(px(width)).h_full().flex_shrink_0().style().clone()
}

pub(crate) fn cached_drawer(width: f32, right_margin: f32) -> StyleRefinement {
    div()
        .w(px(width))
        .mr(px(right_margin))
        .h_full()
        .flex_shrink_0()
        .style()
        .clone()
}

pub(crate) fn cached_flex_h(height: f32) -> StyleRefinement {
    div().flex_1().h(px(height)).style().clone()
}

#[cfg(feature = "spike")]
pub(crate) fn cached_flex_full() -> StyleRefinement {
    div().flex_1().h_full().style().clone()
}
