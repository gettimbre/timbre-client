//! Bottom `74px` translucent transport bar with symmetric left/right wings,
//! hugging favorite control, dead-center Play/Pause, calm theme chips, and
//! zero-rebuild volume dragging.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::volume_slider::{VolumeCallback, VolumeSliderElement};
use crate::app::widgets::{borderless_icon_button, theme_chip};
use crate::icons::{Icon, icon};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::{cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, FontWeight, div, prelude::*, px};
use std::sync::Arc;
use timbre_client_core::{RepeatMode, RightTab};
use timbre_client_kernel::{FavoriteKind, PlaybackState, ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_transport_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_track = self.playback.active_track().cloned();
        let left_meta = self.render_transport_meta(active_track.as_ref(), &tokens, cx);
        let center_controls = self.render_transport_center(&tokens, cx);
        let right_controls = self.render_transport_right(&tokens, cx);

        div()
            .h(px(74.0))
            .w_full()
            .flex_shrink_0()
            .px(px(18.0))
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
        let subtitle = if track.display_artist.trim().is_empty() {
            track.album.clone()
        } else {
            track.display_artist.clone()
        };

        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .id("bar-cover-expand")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.86))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = true;
                        this.focus.focus(window);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        cover_img,
                        track.album_id.as_str(),
                        &track.album,
                        42.0,
                        2.0,
                        false,
                        theme,
                        tokens,
                    )),
            )
            .child(
                div()
                    .w(px(230.0))
                    .flex_shrink()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(track.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(subtitle),
                    ),
            )
            .child(
                borderless_icon_button(
                    "bar-fav",
                    if fav { Icon::HeartFill } else { Icon::Heart },
                    15.0,
                    28.0,
                    fav,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                })),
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
            .w(px(460.0))
            .flex_shrink()
            .min_w(px(260.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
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
                            .w(px(34.0))
                            .h(px(34.0))
                            .rounded(px(4.0))
                            .bg(tokens.accent)
                            .hover(|s| s.opacity(0.90))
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
        let theme_strip = render_theme_chips(self.state.theme, tokens, cx);
        let lyrics_active =
            self.state.right_drawer_open && self.state.right_tab == RightTab::Lyrics;
        let queue_active = self.state.right_drawer_open && self.state.right_tab == RightTab::Queue;

        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .child(theme_strip)
            .child(div().w(px(1.0)).h(px(14.0)).mx(px(4.0)).bg(tokens.line))
            .child(drawer_tab_btn(
                "bar-lyrics",
                Icon::Lyrics,
                RightTab::Lyrics,
                lyrics_active,
                tokens,
                cx,
            ))
            .child(drawer_tab_btn(
                "bar-drawer",
                Icon::Queue,
                RightTab::Queue,
                queue_active,
                tokens,
                cx,
            ))
            .child(render_volume_group(
                volume,
                self.state.theme,
                on_preview,
                on_commit,
                tokens,
                cx,
            ))
            .child(
                borderless_icon_button(
                    "bar-expand",
                    Icon::Expand,
                    15.0,
                    28.0,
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

fn drawer_tab_btn(
    id: &'static str,
    ic: Icon,
    tab: RightTab,
    active: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> impl IntoElement {
    borderless_icon_button(id, ic, 15.0, 28.0, active, tokens)
        .on_click(cx.listener(move |this, _, _, cx| toggle_drawer_tab(this, tab, cx)))
}

fn render_idle_transport_meta(tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .w(px(36.0))
                .h(px(36.0))
                .rounded(px(2.0))
                .border_1()
                .border_color(tokens.line)
                .bg(tokens.pane_subtle)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Albums, 15.0, tokens.ink_faint)),
        )
        .child(
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child("Nothing playing"),
        )
        .into_any_element()
}

fn render_theme_chips(
    current: ThemeMode,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut strip = div().flex().items_center().gap(px(2.0));
    for mode in ThemeMode::ALL {
        strip = strip.child(
            theme_chip(
                format!("bar-theme-{}", mode.label()),
                mode.label(),
                current == mode,
                tokens,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.action_set_theme(mode, cx))),
        );
    }
    strip.into_any_element()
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
        .gap(px(5.0))
        .child(
            borderless_icon_button("bar-vol-mute", vol_icon, 15.0, 26.0, false, tokens).on_click(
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
