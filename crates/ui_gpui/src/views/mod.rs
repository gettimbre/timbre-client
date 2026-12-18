//! Isolated animating leaf views so `window.request_animation_frame()` never
//! forces static sibling chrome subtrees to rebuild or re-layout.

mod ambient_sphere;
mod lyrics;
mod lyrics_offset_bar;
mod rail;
mod scrubber_clock;

pub use ambient_sphere::{AmbientView, SphereView};
pub use lyrics::{LyricsOffsetCallback, LyricsView, empty_lyrics_engine, pick_lyrics_track};
pub(crate) use rail::{DrawerTabProbe, RailView, SidebarNavProbe};
pub(crate) use scrubber_clock::VolumeSliderView;
pub use scrubber_clock::{ClockLabelView, ScrubberView};

use crate::scale::px;
use gpui::{StyleRefinement, div, prelude::*};

pub(crate) fn cached_fill() -> StyleRefinement {
    div().size_full().style().clone()
}

pub(crate) fn cached_fixed(width: f32, height: f32) -> StyleRefinement {
    div().w(px(width)).h(px(height)).style().clone()
}

pub(crate) fn cached_fixed_h(height: f32) -> StyleRefinement {
    div().w_full().h(px(height)).flex_shrink_0().style().clone()
}

pub(crate) fn cached_flex_h(height: f32) -> StyleRefinement {
    div().flex_1().h(px(height)).style().clone()
}

#[cfg(feature = "spike")]
pub(crate) fn cached_flex_full() -> StyleRefinement {
    div().flex_1().h_full().style().clone()
}
