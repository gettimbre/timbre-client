//! Interface scale. Layout code works in unscaled design units: [`px`] turns
//! them into window pixels and [`design`] turns measured pixels back.

use gpui::{Pixels, Window};
use std::cell::Cell;
use timbre_client_core::UiScale;

/// Rem size of the unscaled interface.
const BASE_REM: f32 = 16.0;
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

/// Factor for a window of this size. Enlarging stops where the panes would no
/// longer fit a small window.
fn effective_factor(scale: UiScale, width: f32, height: f32) -> f32 {
    let wanted = scale.factor();
    let room = (width / MIN_LAYOUT_WIDTH).min(height / MIN_LAYOUT_HEIGHT);
    wanted.min(room.max(1.0))
}

/// Set the factor for everything laid out after this call; `true` when it
/// changed and cached views hold sizes of the old one.
pub(crate) fn apply(scale: UiScale, window: &mut Window) -> bool {
    let viewport = window.viewport_size();
    let next = effective_factor(scale, f32::from(viewport.width), f32::from(viewport.height));
    let changed = (FACTOR.replace(next) - next).abs() > f32::EPSILON;
    window.set_rem_size(gpui::px(BASE_REM * next));
    changed
}

#[cfg(test)]
mod tests {
    use super::{FACTOR, design, effective_factor, px};
    use timbre_client_core::UiScale;

    fn factor(percent: u16, width: f32, height: f32) -> f32 {
        effective_factor(UiScale::from_percent(percent), width, height)
    }

    #[test]
    fn lengths_scale_and_convert_back() {
        FACTOR.set(1.25);
        assert_eq!(px(16.0), gpui::px(20.0));
        assert!((design(gpui::px(20.0)) - 16.0).abs() < 1e-4);
        FACTOR.set(1.0);
        assert_eq!(px(16.0), gpui::px(16.0));
    }

    #[test]
    fn a_small_window_limits_enlarging_but_not_shrinking() {
        assert!((factor(140, 2_560.0, 1_440.0) - 1.4).abs() < 1e-4);
        assert!((factor(140, 860.0, 560.0) - 1.0).abs() < 1e-4);
        assert!((factor(90, 860.0, 560.0) - 0.9).abs() < 1e-4);
        let limited = factor(140, 1_032.0, 840.0);
        assert!(limited > 1.19 && limited < 1.21, "{limited}");
    }
}
