//! Flush `72px` bottom frosted glass player bar with `44x44` cover art,
//! hugging coral heart, centered `38x38` satin Play/Pause squircle + rounded
//! scrubber, and symmetric right volume/queue/expand controls.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::join_meta_parts;
use crate::app::volume_slider::{VolumeCallback, VolumeSliderElement};
use crate::app::widgets::{borderless_icon_button, favorite_icon_button};
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use crate::views::{cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, FontWeight, div, prelude::*, px};
use std::sync::Arc;
use timbre_client_core::{RepeatMode, RightTab};
use timbre_client_kernel::{FavoriteKind, PlaybackState, ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_transport_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let active_track = self.playback.active_track().cloned();
        let left_meta = self.render_transport_meta(active_track.as_ref(), &tokens, cx);
        let center_controls = self.render_transport_center(&tokens, cx);
        let right_controls = self.render_transport_right(&tokens, cx);

        div()
            .h(px(72.0))
            .w_full()
            .flex_shrink_0()
            .px(px(22.0))
            .bg(tokens.pane_transport)
            .border_t_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(18.0))
            .child(left_meta)
            .child(center_controls)
            .child(right_controls)
    }

    fn render_transport_meta(
        &mut self,
        active_track: Option<&Track>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(track) = active_track else {
            return render_idle_transport_meta(tokens);
        };
        let theme = self.state.theme;
        let cover_img = track
            .cover_art_id
            .as_ref()
            .and_then(|art_id| self.cover_image(Some(art_id), false, cx));
        let fav = self.is_favorite(FavoriteKind::Track, track.id.as_str());
        let tid = track.id.as_str().to_owned();
        let subtitle = join_meta_parts(&[&track.display_artist, &track.album]);

        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .id("bar-cover-expand")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.86))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = !this.state.expand_open;
                        this.focus.focus(window);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        cover_img,
                        track.album_id.as_str(),
                        &track.album,
                        44.0,
                        7.0,
                        false,
                        theme,
                        tokens,
                    )),
            )
            .child(
                div()
                    .max_w(px(240.0))
                    .flex_shrink()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(track.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .text_size(px(12.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(subtitle),
                    ),
            )
            .child(
                favorite_icon_button("bar-fav", fav, 15.0, 28.0, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                    },
                )),
            )
            .into_any_element()
    }

    fn render_transport_center(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.state.playback_state == PlaybackState::Playing;
        let shuffled = self.playback.queue().is_shuffled();
        let repeat = self.playback.queue().repeat_mode();
        let repeat_icon = if repeat == RepeatMode::One {
            Icon::RepeatOne
        } else {
            Icon::Repeat
        };

        div()
            .flex_1()
            .max_w(px(540.0))
            .min_w(px(280.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        borderless_icon_button(
                            "bar-shuffle",
                            Icon::Shuffle,
                            15.0,
                            28.0,
                            shuffled,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.action_toggle_shuffle(cx))),
                    )
                    .child(
                        borderless_icon_button("bar-prev", Icon::Prev, 16.0, 28.0, false, tokens)
                            .on_click(cx.listener(|this, _, _, cx| this.action_prev_track(cx))),
                    )
                    .child(
                        div()
                            .id("bar-play")
                            .w(px(38.0))
                            .h(px(38.0))
                            .rounded(px(10.0))
                            .bg(tokens.cta_background())
                            .hover(|s| s.opacity(0.92))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx)))
                            .child(icon(
                                if playing { Icon::Pause } else { Icon::Play },
                                15.0,
                                tokens.on_accent,
                            )),
                    )
                    .child(
                        borderless_icon_button("bar-next", Icon::Next, 16.0, 28.0, false, tokens)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_next_track(false, cx);
                            })),
                    )
                    .child(
                        borderless_icon_button(
                            "bar-repeat",
                            repeat_icon,
                            15.0,
                            28.0,
                            repeat != RepeatMode::Off,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx))),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(460.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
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

    fn render_transport_right(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let volume = self.playback.volume();
        let weak_prev = cx.weak_entity();
        let on_preview: VolumeCallback = Arc::new(move |next: f32, cx: &mut gpui::App| {
            let _ = weak_prev.update(cx, |app, _| app.action_preview_volume(next));
        });
        let weak_commit = cx.weak_entity();
        let on_commit: VolumeCallback = Arc::new(move |next: f32, cx: &mut gpui::App| {
            let _ = weak_commit.update(cx, |app, cx| app.action_set_volume(next, cx));
        });
        let queue_active = self.state.right_drawer_open && self.state.right_tab == RightTab::Queue;

        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(render_volume_group(
                volume,
                self.state.theme,
                on_preview,
                on_commit,
                tokens,
                cx,
            ))
            .child(
                borderless_icon_button("bar-drawer", Icon::Queue, 15.0, 30.0, queue_active, tokens)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.expand_open = false;
                        toggle_drawer_tab(this, RightTab::Queue, cx);
                    })),
            )
            .child(
                borderless_icon_button(
                    "bar-expand",
                    Icon::Expand,
                    15.0,
                    30.0,
                    self.state.expand_open,
                    tokens,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.state.expand_open = !this.state.expand_open;
                    this.focus.focus(window);
                    cx.notify();
                })),
            )
            .into_any_element()
    }
}

fn render_idle_transport_meta(tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_card)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Albums, 16.0, tokens.ink_faint)),
        )
        .child(
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child("Nothing playing"),
        )
        .into_any_element()
}

fn render_volume_group(
    volume: f32,
    theme: ThemeMode,
    on_preview: VolumeCallback,
    on_commit: VolumeCallback,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let vol_icon = if volume <= 0.01 {
        Icon::VolumeMute
    } else {
        Icon::Volume
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .mr(px(4.0))
        .child(
            borderless_icon_button("bar-vol-mute", vol_icon, 15.0, 28.0, false, tokens).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.action_toggle_mute(volume, cx);
                }),
            ),
        )
        .child(VolumeSliderElement::new(
            "bar-vol-slider",
            volume,
            theme,
            on_preview,
            on_commit,
        ))
        .into_any_element()
}

fn toggle_drawer_tab(app: &mut TimbreApp, tab: RightTab, cx: &mut Context<TimbreApp>) {
    if app.state.right_drawer_open && app.state.right_tab == tab {
        app.state.right_drawer_open = false;
    } else {
        app.state.right_drawer_open = true;
        app.state.right_tab = tab;
    }
    app.persist_ui_prefs();
    cx.notify();
}
