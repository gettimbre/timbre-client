//! Borderless `300px` right Queue / Lyrics column sitting directly on the
//! ambient Acrylic shell with `text_tab` switcher and borderless controls.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::EnterFrame;
use crate::app::motion_layer::{cached_unless, enter_layer};
use crate::app::widgets::{
    borderless_icon_button, render_equalizer_bars, secondary_icon_button, text_tab_with_underline,
};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fill;
use gpui::{AnyElement, AnyView, Context, FontWeight, div, prelude::*, px};
use timbre_client_core::RightTab;
use timbre_client_kernel::PlaybackState;

impl TimbreApp {
    pub(crate) fn render_right_drawer(
        &mut self,
        tab_frame: Option<EnterFrame>,
        underline_w: f32,
        fading: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_tab = self.state.right_tab;
        let header = self.render_drawer_header(active_tab, underline_w, tokens, cx);
        let body = match active_tab {
            RightTab::Queue => self.render_queue_panel(tokens, cx).into_any_element(),
            RightTab::Lyrics => self
                .render_lyrics_panel(fading, tokens, cx)
                .into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(enter_layer(tab_frame).size_full().child(body)),
            )
    }

    fn render_drawer_header(
        &self,
        active_tab: RightTab,
        underline_w: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_expand(Some(true), window, cx);
                }))
                .into_any_element(),
            ),
            RightTab::Queue => None,
        };

        div()
            .h(px(56.0))
            .px(px(12.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .child(render_drawer_tabs(active_tab, underline_w, tokens, cx))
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_drawer(cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_lyrics_panel(
        &self,
        fading: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let now_strip = self.render_side_now_strip(tokens, cx);

        let lyrics_body = if self.state.playback.has_lyrics {
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .px(px(14.0))
                .py(px(10.0))
                .child(cached_unless(
                    AnyView::from(self.drawer_lyrics.clone()),
                    cached_fill(),
                    fading,
                ))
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
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(now_strip, gpui::ParentElement::child)
            .child(lyrics_body)
            .child(
                div().px(px(12.0)).py(px(10.0)).flex_shrink_0().child(
                    secondary_icon_button(
                        "side-open-expand",
                        Icon::Expand,
                        "Open full stage",
                        false,
                        tokens,
                    )
                    .w_full()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_expand(Some(true), window, cx);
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
        let cover_img = self.cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
        let sub = if track.display_artist.trim().is_empty() {
            track.album.clone()
        } else {
            track.display_artist.clone()
        };
        Some(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(render_cover_box(
                    cover_img,
                    track.album_id.as_str(),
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
    underline_w: f32,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            text_tab_with_underline(
                "drawer-tab-queue",
                "Queue",
                active_tab == RightTab::Queue,
                underline_w,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_drawer_tab(RightTab::Queue, cx);
            })),
        )
        .child(
            text_tab_with_underline(
                "drawer-tab-lyrics",
                "Lyrics",
                active_tab == RightTab::Lyrics,
                underline_w,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_drawer_tab(RightTab::Lyrics, cx);
            })),
        )
        .into_any_element()
}
