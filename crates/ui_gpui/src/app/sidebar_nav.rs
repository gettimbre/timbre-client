//! Primary sidebar navigation list with a single positioned `3x16` Win11
//! accent bar placed by active row index.

use crate::app::TimbreApp;
use crate::app::state::{NavSection, Route};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

pub(crate) const SIDEBAR_ROW_HEIGHT_PX: f32 = 34.0;
pub(crate) const SIDEBAR_ROW_GAP_PX: f32 = 2.0;
pub(crate) const SIDEBAR_INDICATOR_HEIGHT_PX: f32 = 16.0;
pub(crate) const SIDEBAR_INDICATOR_TOP_OFFSET_PX: f32 =
    (SIDEBAR_ROW_HEIGHT_PX - SIDEBAR_INDICATOR_HEIGHT_PX) * 0.5;

fn section_icon(section: NavSection) -> Icon {
    match section {
        NavSection::Search => Icon::Search,
        NavSection::Albums => Icon::Albums,
        NavSection::Artists => Icon::Artists,
        NavSection::Tracks => Icon::Tracks,
        NavSection::Folders => Icon::Folders,
        NavSection::Favorites => Icon::Heart,
        NavSection::Playlists => Icon::Playlists,
    }
}

/// Top offset (in logical px relative to the nav list container) of the active
/// `3x16` accent bar for a `0..6` sidebar row index.
pub(crate) fn sidebar_indicator_top_px(row_idx: usize) -> f32 {
    let idx_f = f32::from(u16::try_from(row_idx).unwrap_or(0));
    idx_f * (SIDEBAR_ROW_HEIGHT_PX + SIDEBAR_ROW_GAP_PX) + SIDEBAR_INDICATOR_TOP_OFFSET_PX
}

impl TimbreApp {
    pub(crate) fn render_sidebar_nav(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let no_recovery = self.state.recovery.full_page.is_none();
        let active_section = self.state.nav_section();
        let active_row_idx = no_recovery
            .then(|| active_section.sidebar_index())
            .flatten();

        let mut rows = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SIDEBAR_ROW_GAP_PX));

        for (idx, section) in NavSection::SIDEBAR.into_iter().enumerate() {
            let active = no_recovery && active_section == section;
            let (fg, icon_fg, bg, weight) = if active {
                (
                    tokens.ink_primary,
                    tokens.accent,
                    tokens.active_fill,
                    FontWeight::SEMIBOLD,
                )
            } else {
                (
                    tokens.ink_secondary,
                    tokens.ink_secondary,
                    gpui::transparent_black(),
                    FontWeight::MEDIUM,
                )
            };
            rows = rows.child(
                div()
                    .id(("nav-sec", idx))
                    .w_full()
                    .h(px(SIDEBAR_ROW_HEIGHT_PX))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .bg(bg)
                    .text_size(px(13.5))
                    .font_weight(weight)
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if active {
                            tokens.active_fill
                        } else {
                            tokens.hover_fill
                        })
                        .text_color(tokens.ink_primary)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate(Route::from_section(section), Some(window), cx);
                    }))
                    .child(icon(section_icon(section), 16.0, icon_fg))
                    .child(section.label()),
            );
        }

        if let Some(row_idx) = active_row_idx {
            rows = rows.child(
                div()
                    .id("sidebar-active-indicator")
                    .absolute()
                    .left(px(4.0))
                    .top(px(sidebar_indicator_top_px(row_idx)))
                    .w(px(3.0))
                    .h(px(SIDEBAR_INDICATOR_HEIGHT_PX))
                    .rounded(px(2.0))
                    .bg(tokens.accent),
            );
        }

        div().px(px(14.0)).child(rows).into_any_element()
    }
}
