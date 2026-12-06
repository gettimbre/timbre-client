//! Integrated frameless glass window controls (`Min`, `Max`, `Close`),
//! draggable header spacer, `Pure | Aura | Light` theme toggle, and `Queue`
//! drawer toggle.

use crate::app::TimbreApp;
use crate::app::state::{NavSection, format_track_count};
use crate::app::widgets::{secondary_icon_button, segment_button};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, Rgba, SharedString, Window, WindowControlArea, div,
    prelude::*, px,
};
use timbre_client_kernel::ThemeMode;

const fn lumina_theme_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Mono => "Pure",
        ThemeMode::Song => "Aura",
        ThemeMode::Light => "Light",
    }
}

pub(crate) fn render_window_controls(tokens: &ThemeTokens) -> AnyElement {
    let close_bg = Rgba {
        r: 204.0 / 255.0,
        g: 62.0 / 255.0,
        b: 68.0 / 255.0,
        a: 0.84,
    };
    let close_border = Rgba {
        r: 220.0 / 255.0,
        g: 76.0 / 255.0,
        b: 82.0 / 255.0,
        a: 0.92,
    };

    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .id("win-ctrl-min")
                .w(px(28.0))
                .h(px(26.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .hover(|s| {
                    s.bg(tokens.hover_fill)
                        .border_color(tokens.line_hi)
                        .text_color(tokens.ink_primary)
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Min)
                .on_click(|_, window, cx| {
                    window.minimize_window();
                    cx.stop_propagation();
                })
                .child(icon(Icon::Minimize, 12.0, tokens.ink_secondary)),
        )
        .child(
            div()
                .id("win-ctrl-max")
                .w(px(28.0))
                .h(px(26.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .hover(|s| {
                    s.bg(tokens.hover_fill)
                        .border_color(tokens.line_hi)
                        .text_color(tokens.ink_primary)
                })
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
                .child(icon(Icon::Maximize, 12.0, tokens.ink_secondary)),
        )
        .child(
            div()
                .id("win-ctrl-close")
                .group("win-close-grp")
                .w(px(28.0))
                .h(px(26.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .hover(move |s| s.bg(close_bg).border_color(close_border))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Close)
                .on_click(|_, window, cx| {
                    window.remove_window();
                    cx.stop_propagation();
                })
                .child(
                    icon(Icon::Close, 12.0, tokens.ink_secondary)
                        .group_hover("win-close-grp", |s| s.text_color(gpui::white())),
                ),
        )
        .into_any_element()
}

pub(crate) fn render_frameless_topbar(
    left_slot: Option<AnyElement>,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .h(px(52.0))
        .w_full()
        .px(px(20.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .when_some(left_slot, gpui::ParentElement::child)
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(render_window_controls(tokens))
        .into_any_element()
}

impl TimbreApp {
    pub(crate) fn render_expand_shell(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let transport_bar = self.render_transport_bar(cx).into_any_element();
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .relative()
                    .child(self.render_expand_overlay(cx)),
            )
            .child(transport_bar)
            .into_any_element()
    }

    pub(crate) fn render_connected_shell(
        &mut self,
        window: &mut Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sidebar = self.state.sidebar_open.then(|| self.render_sidebar(cx));
        let topbar = self.render_workspace_topbar(tokens, cx);
        let main_stage = self.render_main_stage(window, cx);
        let right_drawer = self
            .state
            .right_drawer_open
            .then(|| self.render_right_drawer(cx).into_any_element());
        let transport_bar = self.render_transport_bar(cx).into_any_element();

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .when_some(sidebar, gpui::ParentElement::child)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_hidden()
                            .bg(tokens.pane_stage)
                            .flex()
                            .flex_col()
                            .child(topbar)
                            .child(
                                div()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .h_full()
                                            .overflow_hidden()
                                            .child(main_stage),
                                    )
                                    .when_some(right_drawer, gpui::ParentElement::child),
                            ),
                    ),
            )
            .child(transport_bar)
            .into_any_element()
    }

    pub(crate) fn render_workspace_topbar(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left_slot = self.render_topbar_left_slot(tokens, cx);
        let theme_switch = render_theme_segmented_pill(self.state.theme, tokens, cx);
        let queue_btn = secondary_icon_button(
            "top-queue-btn",
            Icon::Queue,
            "Queue",
            self.state.right_drawer_open,
            tokens,
        )
        .h(px(32.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .on_click(cx.listener(|this, _, _, cx| {
            this.state.right_drawer_open = !this.state.right_drawer_open;
            this.persist_ui_prefs();
            cx.notify();
        }));

        div()
            .h(px(52.0))
            .w_full()
            .pl(px(28.0))
            .pr(px(20.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(left_slot)
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(theme_switch)
            .child(queue_btn)
            .child(render_window_controls(tokens))
            .into_any_element()
    }

    fn render_topbar_left_slot(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        if self.state.full_page_recovery.is_some() {
            return div().into_any_element();
        }
        if self.state.nav == NavSection::Albums && self.state.album_detail_open {
            return secondary_icon_button(
                "top-back-library",
                Icon::ChevronLeft,
                "Library",
                false,
                tokens,
            )
            .h(px(32.0))
            .px(px(12.0))
            .rounded(px(8.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.album_detail_open = false;
                this.state.grid_showing_detail = false;
                cx.notify();
            }))
            .into_any_element();
        }

        let (title, count_str): (&'static str, Option<String>) = match self.state.nav {
            NavSection::Albums => (
                "Albums",
                (!self.state.albums.is_empty()).then(|| self.state.albums.len().to_string()),
            ),
            NavSection::Tracks => (
                "Tracks",
                (!self.state.tracks.is_empty())
                    .then(|| format_track_count(self.state.tracks.len())),
            ),
            NavSection::Artists => (
                "Artists",
                (!self.state.artists.is_empty()).then(|| self.state.artists.len().to_string()),
            ),
            NavSection::Folders => ("Folders", None),
            NavSection::Favorites => ("Favorites", None),
            NavSection::Playlists => (
                "Playlists",
                (!self.state.playlists.is_empty()).then(|| self.state.playlists.len().to_string()),
            ),
            NavSection::Search => ("Search", None),
        };

        div()
            .flex_shrink_0()
            .flex()
            .items_baseline()
            .gap(px(10.0))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink_primary)
                    .child(title),
            )
            .when_some(count_str, |row, count| {
                row.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_faint)
                        .child(count),
                )
            })
            .into_any_element()
    }
}

fn render_theme_segmented_pill(
    current: ThemeMode,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut group = div()
        .flex_shrink_0()
        .p(px(3.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_card)
        .flex()
        .items_center()
        .gap(px(2.0));

    for mode in ThemeMode::ALL {
        group = group.child(
            segment_button(
                SharedString::from(format!("top-theme-{}", mode.as_str())),
                lumina_theme_label(mode),
                current == mode,
                tokens,
            )
            .h(px(26.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .on_click(cx.listener(move |this, _, _, cx| this.action_set_theme(mode, cx))),
        );
    }
    group.into_any_element()
}
