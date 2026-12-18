//! Interface scale. Layout code works in unscaled design units: [`px`] turns
//! them into window pixels and [`design`] turns measured pixels back.

use gpui::Pixels;
use std::cell::Cell;

/// Smallest layout the panes are built for; also the minimum window size.
pub(crate) const MIN_LAYOUT_WIDTH: f32 = 860.0;
pub(crate) const MIN_LAYOUT_HEIGHT: f32 = 560.0;

thread_local! {
    static FACTOR: Cell<f32> = const { Cell::new(1.0) };
}

/// Window pixels of `value` design units.
#[must_use]
pub fn px(value: f32) -> Pixels {
    gpui::px(value * FACTOR.get())
}

/// Design units of a measured length.
#[must_use]
pub fn design(value: Pixels) -> f32 {
    f32::from(value) / FACTOR.get()
}

#[cfg(test)]
mod tests {
    use super::{FACTOR, design, px};

    #[test]
    fn lengths_scale_and_convert_back() {
        FACTOR.set(1.25);
        assert_eq!(px(16.0), gpui::px(20.0));
        assert!((design(gpui::px(20.0)) - 16.0).abs() < 1e-4);
        FACTOR.set(1.0);
        assert_eq!(px(16.0), gpui::px(16.0));
    }
}
