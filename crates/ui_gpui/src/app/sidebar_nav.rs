//! Primary sidebar navigation list with a layout probe feeding the root-level
//! `RailView` vertical accent pill.

use crate::app::TimbreApp;
use crate::app::motion::{SIDEBAR_ROW_GAP_PX, SIDEBAR_ROW_HEIGHT_PX};
use crate::app::state::{NavSection, Route};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, canvas, div, prelude::*};
use std::rc::Rc;

fn section_icon(section: NavSection) -> Icon {
    match section {
        NavSection::Home => Icon::Wave,
        NavSection::Search => Icon::Search,
        NavSection::Albums => Icon::Albums,
        NavSection::Artists => Icon::Artists,
        NavSection::Tracks => Icon::Tracks,
        NavSection::Folders => Icon::Folders,
        NavSection::Favorites => Icon::Heart,
        NavSection::Playlists => Icon::Playlists,
        NavSection::Sources => Icon::Sources,
    }
}

impl TimbreApp {
    pub(crate) fn render_sidebar_nav(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let no_recovery = self.state.recovery.full_page.is_none();
        let active_section = self.state.nav_section();
        let probe_slot = Rc::clone(&self.sidebar_nav_probe);
        let nav_probe = canvas(
            move |bounds, _, _| {
                let mut probe = probe_slot.get();
                probe.local_x = crate::scale::design(bounds.origin.x) - probe.pane_origin_x;
                probe.local_y = crate::scale::design(bounds.origin.y) - probe.pane_origin_y;
                probe.valid = true;
                probe_slot.set(probe);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let mut rows = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SIDEBAR_ROW_GAP_PX))
            .child(nav_probe);

        let show_sources =
            !self.state.connection.offline_mode && self.state.sources.has_providers();
        let show_home = show_sources && !self.state.home.unsupported;
        let sections = show_home
            .then_some(NavSection::Home)
            .into_iter()
            .chain(NavSection::SIDEBAR)
            .chain(show_sources.then_some(NavSection::Sources));

        for (idx, section) in sections.enumerate() {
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

        div().px(px(14.0)).child(rows).into_any_element()
    }
}
