//! Single source of truth for workspace shell dimensions and content-card width
//! math (preferring live measured stage bounds over static window fallback).

use gpui::Window;

/// Open left sidebar width in logical pixels.
pub const SIDEBAR_WIDTH_PX: f32 = 232.0;
/// Left outer gutter width when the sidebar is collapsed.
pub const COLLAPSED_SIDEBAR_GUTTER_PX: f32 = 8.0;
/// Right Queue/Lyrics drawer width (`300px` body + `8px` outer margin).
pub const RIGHT_DRAWER_OUTER_PX: f32 = 308.0;
/// Margin between the content card and the window right edge or right drawer.
pub const CARD_RIGHT_MARGIN_PX: f32 = 8.0;
/// Border thickness (`border_1`) on each vertical side of the raised content card.
pub const CARD_BORDER_PX: f32 = 1.0;
/// Combined horizontal padding (`24px` left + `24px` right) inside content pages.
pub const CARD_INNER_PAD_X_PX: f32 = 48.0;
/// Split-pane list column default width used by Artists and Playlists.
pub const SPLIT_LIST_WIDTH_PX: f32 = 260.0;

/// Responsive split-pane rail width for Artists and Playlists across narrow,
/// standard, and ultrawide viewports.
pub fn split_list_width(card_w: f32) -> f32 {
    if !card_w.is_finite() || card_w <= 0.0 {
        return SPLIT_LIST_WIDTH_PX;
    }
    (card_w * 0.22).clamp(200.0, 280.0).floor()
}

/// Compute `(columns, cover_side)` for a responsive album gallery filling
/// `avail_w` cleanly from narrow split-screen windows up to ultrawide displays.
pub fn fluid_album_grid(avail_w: f32, gap: f32) -> (usize, f32) {
    if !avail_w.is_finite() || avail_w <= 0.0 {
        return (1, 184.0);
    }
    let min_card = if avail_w < 520.0 {
        156.0_f32
    } else {
        184.0_f32
    };
    let max_card = 252.0_f32;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positive finite width ratio clamped to 1..=18 columns"
    )]
    let cols = (((avail_w + gap) / (min_card + gap)).floor() as usize).clamp(1, 18);
    let cols_f = f32::from(u16::try_from(cols).unwrap_or(1)).max(1.0);
    let raw_side = ((avail_w - gap * (cols_f - 1.0)) / cols_f).floor();
    let side = if cols == 1 {
        raw_side.clamp(136.0, max_card).min(avail_w)
    } else {
        raw_side.clamp(min_card, max_card)
    };
    (cols, side)
}

/// Compute even square album card side length inside the Artist Detail column
/// so rows fill cleanly across standard and ultrawide viewports.
pub fn artist_album_grid_side(detail_inner_w: f32) -> f32 {
    fluid_album_grid(detail_inner_w, 24.0).1
}

/// Compute the cold-start inner stage width inside the raised content card's
/// `border_1` perimeter before the first layout pass probes its live bounds.
pub fn cold_card_width(viewport_w: f32, sidebar_open: bool, right_drawer_open: bool) -> f32 {
    if !viewport_w.is_finite() {
        return 0.0;
    }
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
    (viewport_w - left_w - right_w - CARD_RIGHT_MARGIN_PX - 2.0 * CARD_BORDER_PX).max(0.0)
}

/// Shift the cached measured stage width by the exact right-drawer delta on
/// drawer open/close so Frame 0 lays out at its final column count in one pass.
pub fn shift_stage_width_for_drawer(prev: Option<f32>, opening: bool) -> Option<f32> {
    prev.filter(|w| w.is_finite() && *w > 0.0).map(|w| {
        if opening {
            (w - RIGHT_DRAWER_OUTER_PX).max(0.0)
        } else {
            w + RIGHT_DRAWER_OUTER_PX
        }
    })
}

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
    cold_card_width(
        crate::scale::design(window.viewport_size().width),
        sidebar_open,
        right_drawer_open,
    )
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
