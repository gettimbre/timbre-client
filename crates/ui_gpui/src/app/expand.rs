//! Full-viewport Expand overlay (`F` / `Esc`) floating over the living
//! `AmbientGradientElement`, adapting between split lyrics presentation and a
//! balanced centered focal composition when no synced lyrics exist.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_audio_tag, join_meta_parts};
use crate::app::widgets::{borderless_icon_button, format_tag_badge};
use crate::icons::{Icon, icon};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::{cached_fill, cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, FontWeight, div, hsla, prelude::*, px};
use timbre_client_core::RepeatMode;
use timbre_client_kernel::{FavoriteKind, PlaybackState, ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_expand_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_track = self.playback.active_track().cloned();
        let fallback = self.playback.is_fallback_active();
        let audio_tag = active_track
            .as_ref()
            .and_then(|t| format_audio_tag(t, fallback));
        let scrim = if self.state.theme == ThemeMode::Light {
            hsla(0.62, 0.22, 0.96, 0.86)
        } else {
            hsla(0.0, 0.0, 0.03, 0.80)
        };

        let left_panel = self.render_expand_cover_panel(active_track.as_ref(), &tokens, cx);
        let stage = if self.state.has_lyrics {
            div()
                .w_full()
                .max_w(px(1240.0))
                .h_full()
                .flex()
                .items_center()
                .gap(px(64.0))
                .child(left_panel)
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .min_w(px(0.0))
                        .child(AnyView::from(self.expand_lyrics.clone()).cached(cached_fill())),
                )
                .into_any_element()
        } else {
            self.render_expand_centered_stage(left_panel, &tokens)
        };

        div()
            .id("expand-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .bg(scrim)
            .flex()
            .flex_col()
            .child(self.render_expand_topbar(audio_tag, &tokens, cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(56.0))
                    .pb(px(36.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(stage),
            )
    }

    fn render_expand_topbar(
        &self,
        audio_tag: Option<String>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .h(px(56.0))
            .px(px(28.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(22.0))
                            .h(px(22.0))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(
                                AnyView::from(self.expand_sphere.clone())
                                    .cached(cached_fixed(22.0, 22.0)),
                            ),
                    )
                    .when_some(audio_tag, |row, tag| {
                        row.child(format_tag_badge(&tag, tokens))
                    }),
            )
            .child(
                borderless_icon_button("expand-close", Icon::Close, 18.0, 34.0, false, tokens)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = false;
                        this.focus.focus(window);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_expand_centered_stage(
        &self,
        focal_card: AnyElement,
        tokens: &ThemeTokens,
    ) -> AnyElement {
        let next_hint = self.expand_next_up_label();
        div()
            .w(px(440.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.0))
            .child(focal_card)
            .child(
                div()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(tokens.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .child("No synced lyrics")
                    .when_some(next_hint, |row, title| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_right()
                                .child_ellipsis(format!("Up Next  \u{00b7}  {title}")),
                        )
                    }),
            )
            .into_any_element()
    }

    fn expand_next_up_label(&self) -> Option<String> {
        let visible = self.playback.queue().visible_tracks();
        let next_idx = self.playback.queue().current_index().map_or(0, |i| i + 1);
        let next_id = visible.get(next_idx)?;
        self.resolve_track_local(next_id).map(|t| t.title)
    }

    fn render_expand_cover_panel(
        &mut self,
        active_track: Option<&Track>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let hero_img = active_track
            .and_then(|t| t.cover_art_id.clone())
            .and_then(|art_id| self.cover_image(Some(&art_id), true, cx));
        let album_id = active_track
            .map_or("none", |t| t.album_id.as_str())
            .to_owned();
        let album_title = active_track
            .map_or("Timbre", |t| t.album.as_str())
            .to_owned();
        let title = active_track.map_or_else(|| "Nothing playing".to_owned(), |t| t.title.clone());
        let subtitle = active_track.map_or_else(String::new, |t| {
            join_meta_parts(&[&t.display_artist, &t.album])
        });
        let controls = self.render_expand_controls(active_track, tokens, cx);

        div()
            .w(px(360.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.0))
            .child(render_cover_box(
                hero_img,
                &album_id,
                &album_title,
                320.0,
                4.0,
                true,
                theme,
                tokens,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(title),
                    )
                    .when(!subtitle.is_empty(), |col| {
                        col.child(
                            div()
                                .w_full()
                                .text_center()
                                .text_sm()
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(subtitle),
                        )
                    }),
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

    fn render_expand_controls(
        &self,
        active_track: Option<&Track>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playing = self.state.playback_state == PlaybackState::Playing;
        let shuffled = self.playback.queue().is_shuffled();
        let repeat = self.playback.queue().repeat_mode();
        let repeat_icon = if repeat == RepeatMode::One {
            Icon::RepeatOne
        } else {
            Icon::Repeat
        };
        let fav_btn = active_track.map(|tr| {
            let fav = self.is_favorite(FavoriteKind::Track, tr.id.as_str());
            let tid = tr.id.as_str().to_owned();
            borderless_icon_button(
                "exp-fav",
                if fav { Icon::HeartFill } else { Icon::Heart },
                17.0,
                34.0,
                fav,
                tokens,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
            }))
        });

        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(
                borderless_icon_button("exp-shf", Icon::Shuffle, 17.0, 34.0, shuffled, tokens)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.action_toggle_shuffle(cx);
                    })),
            )
            .child(
                borderless_icon_button("exp-prev", Icon::Prev, 19.0, 36.0, false, tokens)
                    .on_click(cx.listener(|this, _, _, cx| this.action_prev_track(cx))),
            )
            .child(
                div()
                    .id("exp-play")
                    .w(px(42.0))
                    .h(px(42.0))
                    .rounded(px(5.0))
                    .bg(tokens.accent)
                    .hover(|s| s.opacity(0.90))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx)))
                    .child(icon(
                        if playing { Icon::Pause } else { Icon::Play },
                        18.0,
                        tokens.on_accent,
                    )),
            )
            .child(
                borderless_icon_button("exp-next", Icon::Next, 19.0, 36.0, false, tokens)
                    .on_click(cx.listener(|this, _, _, cx| this.action_next_track(false, cx))),
            )
            .child(
                borderless_icon_button(
                    "exp-rep",
                    repeat_icon,
                    17.0,
                    34.0,
                    repeat != RepeatMode::Off,
                    tokens,
                )
                .on_click(cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx))),
            )
            .when_some(fav_btn, gpui::ParentElement::child)
            .into_any_element()
    }
}
