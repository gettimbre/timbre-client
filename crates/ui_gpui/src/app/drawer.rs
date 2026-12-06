//! Fixed `316px` right translucent drawer hosting segmented `Queue | Lyrics`
//! switcher, contextual header controls (`Clear` on Queue, `Expand` on
//! Lyrics), and `side-now-strip` Lyrics view.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::widgets::{
    borderless_icon_button, render_equalizer_bars, secondary_icon_button, segment_button,
};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fill;
use gpui::{AnyElement, AnyView, Context, FontWeight, div, prelude::*, px};
use timbre_client_core::RightTab;
use timbre_client_kernel::PlaybackState;

impl TimbreApp {
    pub(crate) fn render_right_drawer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let active_tab = self.state.right_tab;
        let header = self.render_drawer_header(active_tab, &tokens, cx);
        let body = match active_tab {
            RightTab::Queue => self.render_queue_panel(cx).into_any_element(),
            RightTab::Lyrics => self.render_lyrics_panel(cx).into_any_element(),
        };

        div()
            .h_full()
            .py(px(8.0))
            .pr(px(10.0))
            .flex_shrink_0()
            .child(
                div()
                    .w(px(306.0))
                    .h_full()
                    .rounded(px(12.0))
                    .bg(tokens.pane_sidebar)
                    .border_1()
                    .border_color(tokens.line)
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
                            .child(body),
                    ),
            )
    }

    fn render_drawer_header(
        &self,
        active_tab: RightTab,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_queue = !self.playback.queue().is_empty();
        let contextual_tool = match active_tab {
            RightTab::Queue if has_queue => Some(
                div()
                    .id("drawer-clear-queue")
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_faint)
                    .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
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
                    26.0,
                    false,
                    tokens,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.state.expand_open = true;
                    this.focus.focus(window);
                    cx.notify();
                }))
                .into_any_element(),
            ),
            RightTab::Queue => None,
        };

        div()
            .h(px(46.0))
            .px(px(14.0))
            .border_b_1()
            .border_color(tokens.line)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .child(render_drawer_tabs(active_tab, tokens, cx))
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
                            14.0,
                            26.0,
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.right_drawer_open = false;
                            this.persist_ui_prefs();
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_lyrics_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let now_strip = self.render_side_now_strip(&tokens, cx);

        let lyrics_body = if self.state.has_lyrics {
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
                        .child("No lyrics available for this track"),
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
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(tokens.line)
                    .flex_shrink_0()
                    .child(
                        secondary_icon_button(
                            "side-open-expand",
                            Icon::Expand,
                            "Open Full Stage",
                            false,
                            &tokens,
                        )
                        .w_full()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.state.expand_open = true;
                            this.focus.focus(window);
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_side_now_strip(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.state.theme;
        let track = self.playback.active_track().cloned()?;
        let playing = self.state.playback_state == PlaybackState::Playing;
        let cover_img = track
            .cover_art_id
            .as_ref()
            .and_then(|art_id| self.cover_image(Some(art_id), false, cx));
        let sub = if track.display_artist.trim().is_empty() {
            track.album.clone()
        } else {
            track.display_artist.clone()
        };
        Some(
            div()
                .px(px(14.0))
                .py(px(11.0))
                .border_b_1()
                .border_color(tokens.line)
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(render_cover_box(
                    cover_img,
                    track.album_id.as_str(),
                    &track.album,
                    34.0,
                    6.0,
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
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_primary)
                                .child_ellipsis(track.title),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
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
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .p(px(3.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_card)
        .flex()
        .items_center()
        .gap(px(2.0))
        .child(
            segment_button(
                "drawer-tab-queue",
                "Queue",
                active_tab == RightTab::Queue,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.right_tab = RightTab::Queue;
                this.persist_ui_prefs();
                cx.notify();
            })),
        )
        .child(
            segment_button(
                "drawer-tab-lyrics",
                "Lyrics",
                active_tab == RightTab::Lyrics,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.right_tab = RightTab::Lyrics;
                this.persist_ui_prefs();
                cx.notify();
            })),
        )
        .into_any_element()
}
