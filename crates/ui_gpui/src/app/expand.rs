//! Full-viewport Expand overlay (`F` / `Esc`) floating over the living
//! `AmbientGradientElement` with focal cover art, subtle format tag,
//! hardware `42x42` Play/Pause, cached `ScrubberView`, and full-height
//! `SpringLyricsElement`.

use crate::app::TimbreApp;
use crate::app::state::format_audio_tag;
use crate::app::widgets::{format_tag_badge, primary_button, render_cover_box, secondary_button};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::{cached_fill, cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, div, prelude::*, px};
use timbre_client_core::RepeatMode;
use timbre_client_kernel::{PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_expand_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_track = self.playback.active_track().cloned();
        let fallback = self.playback.is_fallback_active();
        let audio_tag = active_track
            .as_ref()
            .and_then(|t| format_audio_tag(t, fallback));
        let left_panel = self.render_expand_cover_panel(active_track.as_ref(), tokens, cx);
        let right_panel = self.render_expand_lyrics_panel(tokens);

        div()
            .id("expand-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .bg(tokens.pane_sidebar)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(54.0))
                    .px(px(24.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(match audio_tag {
                        Some(tag) => format_tag_badge(&tag, tokens).into_any_element(),
                        None => div().into_any_element(),
                    })
                    .child(
                        secondary_button("expand-close", "Close (Esc)", false, tokens).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.state.expand_open = false;
                                this.focus.focus(window);
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(48.0))
                    .pb(px(36.0))
                    .flex()
                    .items_center()
                    .gap(px(56.0))
                    .child(left_panel)
                    .child(right_panel),
            )
    }

    fn render_expand_cover_panel(
        &mut self,
        active_track: Option<&Track>,
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero_img = active_track
            .and_then(|t| t.cover_art_id.clone())
            .and_then(|art_id| self.cover_image(Some(&art_id), true, cx));
        let album_id = active_track
            .map_or("none", |t| t.album_id.as_str())
            .to_owned();
        let title = active_track.map_or_else(|| "Nothing playing".to_owned(), |t| t.title.clone());
        let subtitle = active_track.map_or_else(String::new, |t| {
            format!("{} - {}", t.display_artist, t.album)
        });
        let controls = self.render_expand_controls(tokens, cx);

        div()
            .w(px(360.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(render_cover_box(
                hero_img, &album_id, 340.0, 4.0, true, tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_lg()
                            .text_color(tokens.ink_primary)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.ink_secondary)
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        AnyView::from(self.expand_elapsed_label.clone())
                            .cached(cached_fixed(38.0, 16.0)),
                    )
                    .child(AnyView::from(self.expand_scrubber.clone()).cached(cached_flex_h(16.0)))
                    .child(
                        AnyView::from(self.expand_duration_label.clone())
                            .cached(cached_fixed(38.0, 16.0)),
                    ),
            )
            .child(controls)
            .into_any_element()
    }

    fn render_expand_controls(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.state.playback_state == PlaybackState::Playing;
        let shuffled = self.playback.queue().is_shuffled();
        let repeat = self.playback.queue().repeat_mode();
        let repeat_label = match repeat {
            RepeatMode::Off => "Rep",
            RepeatMode::All => "Rep All",
            RepeatMode::One => "Rep 1",
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                secondary_button("exp-shf", "Shf", shuffled, tokens).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.action_toggle_shuffle(cx);
                    },
                )),
            )
            .child(
                secondary_button("exp-prev", "|<", false, tokens)
                    .w(px(38.0))
                    .h(px(36.0))
                    .px(px(0.0))
                    .on_click(cx.listener(|this, _, _, cx| this.action_prev_track(cx))),
            )
            .child(
                primary_button("exp-play", if playing { "||" } else { ">" }, tokens)
                    .w(px(42.0))
                    .h(px(42.0))
                    .px(px(0.0))
                    .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx))),
            )
            .child(
                secondary_button("exp-next", ">|", false, tokens)
                    .w(px(38.0))
                    .h(px(36.0))
                    .px(px(0.0))
                    .on_click(cx.listener(|this, _, _, cx| this.action_next_track(false, cx))),
            )
            .child(
                secondary_button("exp-rep", repeat_label, repeat != RepeatMode::Off, tokens)
                    .on_click(cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx))),
            )
            .into_any_element()
    }

    fn render_expand_lyrics_panel(&self, tokens: ThemeTokens) -> AnyElement {
        div()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .child(if self.state.has_lyrics {
                AnyView::from(self.expand_lyrics.clone())
                    .cached(cached_fill())
                    .into_any_element()
            } else {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.ink_faint)
                            .child("No synced lyrics for this track"),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}
