//! Borderless `300px` right Queue / Lyrics column sitting directly on the
//! ambient Acrylic shell. Static header + now-strip stay inside the cached
//! `DrawerPaneView`, while `LyricsView` and the gliding tab-underline `RailView`
//! mount as root-level siblings in `window_chrome`.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::TEXT_TAB_UNDERLINE_WIDTH_PX;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{borderless_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use crate::views::{DrawerTabProbe, cached_fill};
use gpui::{
    AnyElement, AnyView, Context, ElementId, FontWeight, SharedString, canvas, div, prelude::*,
};
use std::cell::Cell;
use std::rc::Rc;
use timbre_client_core::RightTab;
use timbre_client_kernel::PlaybackState;

pub(crate) const DRAWER_HEADER_HEIGHT_PX: f32 = 56.0;
pub(crate) const DRAWER_NOW_STRIP_HEIGHT_PX: f32 = 56.0;

impl TimbreApp {
    /// Render the cached portion of the right drawer (`Queue` renders full
    /// height; `Lyrics` renders header + optional `56px` now-strip only).
    pub(crate) fn render_right_drawer_pane(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_tab = self.state.right_tab;
        let header = self.render_drawer_header(active_tab, tokens, cx);
        let probe_slot = Rc::clone(&self.drawer_tab_probe);
        let origin_probe = canvas(
            move |bounds, _, _| {
                let mut probe = probe_slot.get();
                probe.pane_origin_x = crate::scale::design(bounds.origin.x);
                probe.pane_origin_y = crate::scale::design(bounds.origin.y);
                probe_slot.set(probe);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let mut pane = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(origin_probe)
            .child(header);

        match active_tab {
            RightTab::Queue => {
                pane = pane.child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .overflow_hidden()
                        .child(self.render_queue_panel(tokens, cx)),
                );
            }
            RightTab::Lyrics => {
                if let Some(strip) = self.render_side_now_strip(tokens, cx) {
                    pane = pane.child(strip);
                }
            }
        }
        pane
    }

    /// Render the root-level Lyrics body mounted below `DrawerPaneView` so
    /// playing lyrics repaints never invalidate the cached drawer header.
    pub(crate) fn render_drawer_lyrics_body(&self, tokens: &ThemeTokens) -> AnyElement {
        if self.state.playback.has_lyrics {
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .px(px(14.0))
                .py(px(10.0))
                .child(AnyView::from(self.drawer_lyrics.clone()).cached(cached_fill()))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("No lyrics available for this song"),
                )
                .into_any_element()
        }
    }

    fn render_drawer_header(
        &self,
        active_tab: RightTab,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let has_queue = !self.playback.queue().is_empty();
        let contextual_tool = match active_tab {
            RightTab::Queue if has_queue => Some(
                div()
                    .id("drawer-clear-queue")
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .hover(|s| s.text_color(tokens.ink_primary))
                    .cursor_pointer()
                    .tip("Clear queue", theme)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.action_clear_queue(cx);
                    }))
                    .child("Clear")
                    .into_any_element(),
            ),
            RightTab::Lyrics => Some(
                borderless_icon_button(
                    "drawer-expand-lyrics",
                    Icon::Expand,
                    14.0,
                    28.0,
                    false,
                    tokens,
                )
                .tip("Expand lyrics (F)", theme)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_expand(Some(true), window, cx);
                }))
                .into_any_element(),
            ),
            RightTab::Queue => None,
        };

        div()
            .h(px(DRAWER_HEADER_HEIGHT_PX))
            .px(px(12.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .child(render_drawer_tabs(
                active_tab,
                &self.drawer_tab_probe,
                tokens,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .when_some(contextual_tool, gpui::ParentElement::child)
                    .child(
                        borderless_icon_button(
                            "drawer-close",
                            Icon::Close,
                            13.0,
                            28.0,
                            false,
                            tokens,
                        )
                        .tip("Close panel", theme)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_drawer(cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_side_now_strip(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.state.theme;
        let track = self.playback.active_track()?;
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let cover_img = self.focal_cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
        let sub = if track.display_artist.trim().is_empty() {
            track.album.clone()
        } else {
            track.display_artist.clone()
        };
        Some(
            div()
                .id("drawer-now-expand")
                .h(px(DRAWER_NOW_STRIP_HEIGHT_PX))
                .mx(px(4.0))
                .px(px(8.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(tokens.hover_fill))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_expand(Some(true), window, cx);
                }))
                .child(render_cover_box(
                    cover_img,
                    track.art_seed(),
                    &track.album,
                    40.0,
                    5.0,
                    false,
                    theme,
                    tokens,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.ink_primary)
                                .child_ellipsis(track.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(sub),
                        ),
                )
                .child(render_equalizer_bars(playing, tokens))
                .into_any_element(),
        )
    }
}

fn render_drawer_tabs(
    active_tab: RightTab,
    probe_cell: &Rc<Cell<DrawerTabProbe>>,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            drawer_text_tab(
                "drawer-tab-queue",
                "Queue",
                active_tab == RightTab::Queue,
                Rc::clone(probe_cell),
                false,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_drawer_tab(RightTab::Queue, cx);
            })),
        )
        .child(
            drawer_text_tab(
                "drawer-tab-lyrics",
                "Lyrics",
                active_tab == RightTab::Lyrics,
                Rc::clone(probe_cell),
                true,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_drawer_tab(RightTab::Lyrics, cx);
            })),
        )
        .into_any_element()
}

fn drawer_text_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    probe_cell: Rc<Cell<DrawerTabProbe>>,
    is_lyrics: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let fg = if selected {
        tokens.ink_primary
    } else {
        tokens.ink_secondary
    };
    let weight = if selected {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    };
    let underline_probe = canvas(
        move |bounds, _, _| {
            let mut probe = probe_cell.get();
            let center_local_x = crate::scale::design(bounds.origin.x)
                + crate::scale::design(bounds.size.width) * 0.5
                - probe.pane_origin_x;
            probe.underline_local_y = crate::scale::design(bounds.origin.y) - probe.pane_origin_y;
            if is_lyrics {
                probe.lyrics_local_x = center_local_x;
                probe.valid = true;
            } else {
                probe.queue_local_x = center_local_x;
            }
            probe_cell.set(probe);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0();

    div()
        .id(id)
        .px(px(6.0))
        .pt(px(6.0))
        .pb(px(2.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .text_size(px(13.0))
        .font_weight(weight)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.text_color(tokens.ink_primary))
        .child(label.into())
        .child(
            div()
                .relative()
                .w(px(TEXT_TAB_UNDERLINE_WIDTH_PX))
                .h(px(2.0))
                .child(underline_probe),
        )
}
