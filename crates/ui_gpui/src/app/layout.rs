//! Single source of truth for workspace shell dimensions and content-card width
//! math (preferring live measured stage bounds over static window fallback).

use gpui::Window;

/// Open left sidebar width in logical pixels.
pub(crate) const SIDEBAR_WIDTH_PX: f32 = 232.0;
/// Left outer gutter width when the sidebar is collapsed.
pub(crate) const COLLAPSED_SIDEBAR_GUTTER_PX: f32 = 8.0;
/// Right Queue/Lyrics drawer width (`300px` body + `8px` outer margin).
pub(crate) const RIGHT_DRAWER_OUTER_PX: f32 = 308.0;
/// Margin between the content card and the window right edge or right drawer.
pub(crate) const CARD_RIGHT_MARGIN_PX: f32 = 8.0;
/// Combined horizontal padding (`24px` left + `24px` right) inside content pages.
pub(crate) const CARD_INNER_PAD_X_PX: f32 = 48.0;
/// Split-pane list column width used by Artists and Playlists.
pub(crate) const SPLIT_LIST_WIDTH_PX: f32 = 260.0;

/// Available width of the raised content card in logical pixels, preferring
/// `measured_card_w` from the last layout pass whenever available.
pub(crate) fn content_card_width(
    window: &Window,
    sidebar_open: bool,
    right_drawer_open: bool,
    measured_card_w: Option<f32>,
) -> f32 {
    if let Some(w) = measured_card_w
        && w.is_finite()
        && w > 0.0
    {
        return w;
    }
    let vp_w = f32::from(window.viewport_size().width);
    let left_w = if sidebar_open {
        SIDEBAR_WIDTH_PX
    } else {
        COLLAPSED_SIDEBAR_GUTTER_PX
    };
    let right_w = if right_drawer_open {
        RIGHT_DRAWER_OUTER_PX
    } else {
        0.0
    };
    (vp_w - left_w - right_w - CARD_RIGHT_MARGIN_PX).max(0.0)
}

/// Available padded inner width inside the raised content card.
pub(crate) fn content_card_inner_width(
    window: &Window,
    sidebar_open: bool,
    right_drawer_open: bool,
    measured_card_w: Option<f32>,
) -> f32 {
    (content_card_width(window, sidebar_open, right_drawer_open, measured_card_w)
        - CARD_INNER_PAD_X_PX)
        .max(176.0)
}
