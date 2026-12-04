//! Bottom `72px` translucent transport bar with cover thumbnail, hardware-key
//! `32x32` Play/Pause, cached `ScrubberView`, `Mono | Song | Light` theme toggle,
//! interactive volume control, output settings, drawer toggle, and Expand trigger.

use crate::app::TimbreApp;
use crate::app::widgets::{primary_button, render_cover_box, secondary_button};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::{cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, SharedString, div, prelude::*, px};
use timbre_client_core::RepeatMode;
use timbre_client_kernel::{FavoriteKind, PlaybackState, ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_transport_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_track = self.playback.active_track().cloned();
        let left_meta = self.render_transport_meta(active_track.as_ref(), tokens, cx);
        let center_controls = self.render_transport_center(tokens, cx);
        let right_controls = self.render_transport_right(tokens, cx);

        div()
            .h(px(72.0))
            .flex_shrink_0()
            .px(px(16.0))
            .bg(tokens.pane_transport)
            .border_t_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(left_meta)
            .child(center_controls)
            .child(right_controls)
    }

    fn render_transport_meta(
        &mut self,
        active_track: Option<&Track>,
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cover_img = active_track
            .and_then(|t| t.cover_art_id.clone())
            .and_then(|art_id| self.cover_image(Some(&art_id), false, cx));

        match active_track {
            Some(track) => {
                let fav = self.is_favorite(FavoriteKind::Track, track.id.as_str());
                let tid = track.id.as_str().to_owned();
                div()
                    .w(px(260.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(render_cover_box(
                        cover_img,
                        track.album_id.as_str(),
                        44.0,
                        2.0,
                        false,
                        tokens,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.ink_primary)
                                    .truncate()
                                    .child(track.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.ink_secondary)
                                    .truncate()
                                    .child(track.display_artist.clone()),
                            ),
                    )
                    .child(
                        secondary_button("bar-fav", if fav { "*" } else { "+" }, fav, tokens)
                            .w(px(28.0))
                            .h(px(28.0))
                            .px(px(0.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                            })),
                    )
                    .into_any_element()
            }
            None => div()
                .w(px(260.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Nothing playing"),
                )
                .into_any_element(),
        }
    }

    fn render_transport_center(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.state.playback_state == PlaybackState::Playing;
        let shuffled = self.playback.queue().is_shuffled();
        let repeat = self.playback.queue().repeat_mode();
        let repeat_label = match repeat {
            RepeatMode::Off => "Rep",
            RepeatMode::All => "Rep All",
            RepeatMode::One => "Rep 1",
        };

        div()
            .flex_1()
            .min_w(px(280.0))
            .max_w(px(640.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        secondary_button("bar-shuffle", "Shf", shuffled, tokens)
                            .h(px(28.0))
                            .px(px(8.0))
                            .on_click(cx.listener(|this, _, _, cx| this.action_toggle_shuffle(cx))),
                    )
                    .child(
                        secondary_button("bar-prev", "|<", false, tokens)
                            .w(px(30.0))
                            .h(px(28.0))
                            .px(px(0.0))
                            .on_click(cx.listener(|this, _, _, cx| this.action_prev_track(cx))),
                    )
                    .child(
                        primary_button("bar-play", if playing { "||" } else { ">" }, tokens)
                            .w(px(32.0))
                            .h(px(32.0))
                            .px(px(0.0))
                            .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx))),
                    )
                    .child(
                        secondary_button("bar-next", ">|", false, tokens)
                            .w(px(30.0))
                            .h(px(28.0))
                            .px(px(0.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_next_track(false, cx);
                            })),
                    )
                    .child(
                        secondary_button(
                            "bar-repeat",
                            repeat_label,
                            repeat != RepeatMode::Off,
                            tokens,
                        )
                        .h(px(28.0))
                        .px(px(8.0))
                        .on_click(cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx))),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        AnyView::from(self.bar_elapsed_label.clone())
                            .cached(cached_fixed(38.0, 16.0)),
                    )
                    .child(AnyView::from(self.scrubber.clone()).cached(cached_flex_h(16.0)))
                    .child(
                        AnyView::from(self.bar_duration_label.clone())
                            .cached(cached_fixed(38.0, 16.0)),
                    ),
            )
            .into_any_element()
    }

    fn render_transport_right(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let volume = self.playback.volume();

        let mut theme_strip = div().flex().items_center().gap(px(3.0));
        for mode in ThemeMode::ALL {
            let selected = self.state.theme == mode;
            theme_strip = theme_strip.child(
                secondary_button(
                    SharedString::from(format!("bar-theme-{}", mode.label())),
                    mode.label(),
                    selected,
                    tokens,
                )
                .h(px(26.0))
                .px(px(7.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_theme(mode, cx);
                })),
            );
        }

        let mut vol_steps = div().flex().items_center().gap(px(2.0));
        for step in 0..=5u8 {
            let target_vol = f32::from(step) / 5.0;
            let lit = volume + 0.05 >= target_vol && step > 0;
            let bar_h = 4.0 + f32::from(step) * 2.0;
            vol_steps = vol_steps.child(
                div()
                    .id(SharedString::from(format!("vol-step-{step}")))
                    .w(px(7.0))
                    .h(px(18.0))
                    .flex()
                    .items_end()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_set_volume(target_vol, cx);
                    }))
                    .child(div().w(px(4.0)).h(px(bar_h)).rounded(px(1.0)).bg(if lit {
                        tokens.accent
                    } else {
                        tokens.line_hi
                    })),
            );
        }

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(theme_strip)
            .child(vol_steps)
            .child(
                secondary_button("bar-drawer", "Queue", self.state.right_drawer_open, tokens)
                    .h(px(26.0))
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.right_drawer_open = !this.state.right_drawer_open;
                        this.persist_ui_prefs();
                        cx.notify();
                    })),
            )
            .child(
                secondary_button("bar-expand", "Expand", self.state.expand_open, tokens)
                    .h(px(26.0))
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = !this.state.expand_open;
                        this.focus.focus(window);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
