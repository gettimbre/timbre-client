//! Frameless shell chrome: `40px` top strip with static Album Detail back
//! chevron, draggable titlebar region, flush Win11 `46x40` caption buttons, and
//! root-level sibling composition of cached panes and animating leaves.

use crate::app::TimbreApp;
use crate::app::drawer::{DRAWER_HEADER_HEIGHT_PX, DRAWER_NOW_STRIP_HEIGHT_PX};
use crate::app::layout::{CARD_RIGHT_MARGIN_PX, COLLAPSED_SIDEBAR_GUTTER_PX, SIDEBAR_WIDTH_PX};
use crate::app::state::Route;
use crate::app::surface::content_surface;
use crate::icons::{Icon, icon};
use crate::theme::{ThemeTokens, palette_detail_wash_top};
use crate::views::{cached_fill, cached_fixed, cached_fixed_h};
use gpui::{AnyElement, AnyView, Context, Hsla, Rgba, WindowControlArea, div, prelude::*, px};
use timbre_client_core::RightTab;
use timbre_client_kernel::ThemeMode;

const WINDOW_CONTROLS_WIDTH_PX: f32 = 138.0;
const TRANSPORT_BAR_HEIGHT_PX: f32 = 76.0;

pub(crate) fn render_window_controls(
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let close_hover: Hsla = Rgba {
        r: 196.0 / 255.0,
        g: 43.0 / 255.0,
        b: 28.0 / 255.0,
        a: 1.0,
    }
    .into();

    div()
        .flex_shrink_0()
        .h(px(40.0))
        .flex()
        .items_center()
        .child(
            div()
                .id("win-ctrl-min")
                .occlude()
                .w(px(46.0))
                .h(px(40.0))
                .hover(|s| s.bg(tokens.control_fill))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Min)
                .on_click(|_, window, cx| {
                    window.minimize_window();
                    cx.stop_propagation();
                })
                .child(icon(Icon::Minimize, 10.0, tokens.ink_secondary)),
        )
        .child(
            div()
                .id("win-ctrl-max")
                .occlude()
                .w(px(46.0))
                .h(px(40.0))
                .hover(|s| s.bg(tokens.control_fill))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Max)
                .on_click(|_, window, cx| {
                    // On Windows, GPUI's `zoom_window` only maximizes, whereas
                    // propagating to the native NC handler restores cleanly.
                    if !(cfg!(target_os = "windows") && window.is_maximized()) {
                        window.zoom_window();
                        cx.stop_propagation();
                    }
                })
                .child(icon(Icon::Maximize, 10.0, tokens.ink_secondary)),
        )
        .child(
            div()
                .id("win-ctrl-close")
                .occlude()
                .group("win-close-grp")
                .w(px(46.0))
                .h(px(40.0))
                .hover(move |s| s.bg(close_hover))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Close)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.persist_ui_prefs();
                    window.remove_window();
                    cx.stop_propagation();
                }))
                .child(
                    icon(Icon::Close, 10.0, tokens.ink_secondary)
                        .group_hover("win-close-grp", |s| s.text_color(gpui::white())),
                ),
        )
        .into_any_element()
}

pub(crate) fn render_frameless_topbar(
    left_slot: Option<AnyElement>,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    render_frameless_topbar_with_controls(left_slot, true, tokens, cx)
}

pub(crate) fn render_frameless_topbar_with_controls(
    left_slot: Option<AnyElement>,
    include_controls: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let right_slot = if include_controls {
        render_window_controls(tokens, cx)
    } else {
        div()
            .w(px(WINDOW_CONTROLS_WIDTH_PX))
            .h(px(40.0))
            .flex_shrink_0()
            .into_any_element()
    };

    div()
        .h(px(40.0))
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .when_some(left_slot, |bar, slot| bar.pl(px(10.0)).child(slot))
        .child(
            div()
                .flex_1()
                .h_full()
                .occlude()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(right_slot)
        .into_any_element()
}

impl TimbreApp {
    /// Compose the full connected shell stack: persistent cached workspace,
    /// animated Expand sheet layer, root bottom transport bar, and pinned
    /// top-right OS caption buttons that never move or blink during Expand.
    pub(crate) fn render_connected_layers(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let workspace = self.render_connected_workspace(tokens, cx);
        let (bar_theme, bar_tokens) = if self.state.expand_bar_dark {
            let (theme, _) = self.expand_theme_and_palette(cx);
            (theme, self.expand_tokens(cx))
        } else {
            (self.state.theme, *tokens)
        };
        let controls_tokens = if self.state.expand_controls_dark {
            self.expand_tokens(cx)
        } else {
            *tokens
        };
        let transport_bar = self
            .render_transport_bar_with_tokens(bar_theme, &bar_tokens, cx)
            .into_any_element();
        let controls = render_window_controls(&controls_tokens, cx);

        let mut stack = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(workspace);

        if self.state.expand_mounted {
            stack = stack.child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(AnyView::from(self.expand_sheet.clone())),
            );
        }

        stack
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(TRANSPORT_BAR_HEIGHT_PX))
                    .child(transport_bar),
            )
            .child(div().absolute().top_0().right_0().child(controls))
            .into_any_element()
    }

    fn render_connected_workspace(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sidebar_open = self.state.sidebar_open;
        let sidebar = sidebar_open.then(|| self.render_sidebar_slot());
        let topbar = self.render_workspace_topbar(tokens, cx);
        let wash = self.album_detail_card_wash(tokens, cx);
        let stage_cached = AnyView::from(self.stage_pane.clone())
            .cached(cached_fill())
            .into_any_element();
        let stage_host = if self.state.hero_flight.is_some() {
            div()
                .relative()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_hidden()
                .child(stage_cached)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .child(AnyView::from(self.hero_flight_view.clone())),
                )
                .into_any_element()
        } else {
            stage_cached
        };
        let card = content_surface(stage_host, wash, self.state.theme, tokens);
        let right_drawer = self
            .state
            .right_drawer_open
            .then(|| self.render_drawer_slot(tokens));

        div()
            .relative()
            .size_full()
            .pb(px(TRANSPORT_BAR_HEIGHT_PX))
            .overflow_hidden()
            .flex()
            .when_some(sidebar, gpui::ParentElement::child)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(topbar)
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .when(!sidebar_open, |row| row.pl(px(COLLAPSED_SIDEBAR_GUTTER_PX)))
                            .flex()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .h_full()
                                    .mr(px(CARD_RIGHT_MARGIN_PX))
                                    .flex()
                                    .child(card),
                            )
                            .when_some(right_drawer, gpui::ParentElement::child),
                    ),
            )
            .into_any_element()
    }

    fn render_sidebar_slot(&self) -> AnyElement {
        // Keep the animated brand sphere and vertical accent rail as siblings
        // of `SidebarPaneView` so their repaints never invalidate the pane cache.
        div()
            .relative()
            .w(px(SIDEBAR_WIDTH_PX))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .child(AnyView::from(self.sidebar_pane.clone()).cached(cached_fill()))
            .child(
                div().absolute().left(px(18.0)).top(px(13.0)).child(
                    AnyView::from(self.brand_sphere.clone()).cached(cached_fixed(22.0, 22.0)),
                ),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(AnyView::from(self.sidebar_rail.clone()).cached(cached_fill())),
            )
            .into_any_element()
    }

    fn render_drawer_slot(&self, tokens: &ThemeTokens) -> AnyElement {
        let mut col = div()
            .relative()
            .w(px(300.0))
            .mr(px(8.0))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_col();

        match self.state.right_tab {
            RightTab::Queue => {
                col = col.child(AnyView::from(self.drawer_pane.clone()).cached(cached_fill()));
            }
            RightTab::Lyrics => {
                let top_h = DRAWER_HEADER_HEIGHT_PX
                    + if self.playback.active_track().is_some() {
                        DRAWER_NOW_STRIP_HEIGHT_PX
                    } else {
                        0.0
                    };
                col = col
                    .child(AnyView::from(self.drawer_pane.clone()).cached(cached_fixed_h(top_h)))
                    .child(self.render_drawer_lyrics_body(tokens));
            }
        }

        col.child(
            div()
                .absolute()
                .inset_0()
                .child(AnyView::from(self.drawer_rail.clone()).cached(cached_fill())),
        )
        .into_any_element()
    }

    pub(crate) fn album_detail_card_wash(
        &self,
        tokens: &ThemeTokens,
        cx: &Context<Self>,
    ) -> Option<Hsla> {
        if self.state.theme != ThemeMode::Song
            || !self.state.route.is_album_detail()
            || self.state.recovery.full_page.is_some()
        {
            return None;
        }
        let art_id = self
            .state
            .selected_album
            .value()
            .and_then(|d| d.album.cover_art_id.as_ref())
            .or_else(|| {
                let id = self.state.selected_album.id()?;
                self.state
                    .catalog
                    .albums
                    .iter()
                    .find(|a| &a.id == id)
                    .and_then(|a| a.cover_art_id.as_ref())
            })?;
        let pal = self.art_cache.read(cx).palette(art_id)?;
        Some(palette_detail_wash_top(pal, false, tokens.surface.a))
    }

    fn render_workspace_topbar(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let show_back =
            self.state.recovery.full_page.is_none() && self.state.route.is_album_detail();
        let back_btn = show_back.then(|| {
            div()
                .id("top-back-library")
                .w(px(28.0))
                .h(px(28.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(tokens.control_fill))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.navigate(Route::Albums { detail: None }, Some(window), cx);
                }))
                .child(icon(Icon::ChevronLeft, 16.0, tokens.ink_primary))
                .into_any_element()
        });

        render_frameless_topbar_with_controls(back_btn, false, tokens, cx)
    }
}
