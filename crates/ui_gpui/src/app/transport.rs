//! `76px` bottom transport bar sitting directly on the ambient Acrylic shell
//! with `48x48` cover art, hugging heart, `36px` circular Play/Pause, `16px`
//! transport icons with `3px` active dots, `96px` volume slider, and Queue /
//! Lyrics / Expand controls.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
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
    pub(crate) fn render_transport_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.theme_tokens(cx);
        self.render_transport_bar_with_tokens(&tokens, cx)
    }

    pub(crate) fn render_transport_bar_with_tokens(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track = self.playback.active_track().cloned();
        let left_meta = self.render_transport_meta(active_track.as_ref(), tokens, cx);
        let center_controls = self.render_transport_center(tokens, cx);
        let right_controls = self.render_transport_right(tokens, cx);

        div()
            .h(px(76.0))
            .w_full()
            .flex_shrink_0()
            .px(px(20.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(18.0))
            .child(left_meta)
            .child(center_controls)
            .child(right_controls)
            .into_any_element()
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
            .and_then(|art_id| self.cover_image(Some(art_id), ArtSize::Mini, cx));
        let fav = self.is_favorite(FavoriteKind::Track, track.id.as_str());
        let tid = track.id.as_str().to_owned();
        let subtitle = if track.display_artist.trim().is_empty() {
            track.album.clone()
        } else {
            join_meta_parts(&[&track.display_artist, &track.album])
        };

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
                        this.sync_leaf_views(cx);
                        cx.notify();
                    }))
                    .child(render_cover_box(
                        cover_img,
                        track.album_id.as_str(),
                        &track.album,
                        48.0,
                        6.0,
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
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(track.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .text_size(px(12.5))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(subtitle),
                    ),
            )
            .child(
                favorite_icon_button("bar-fav", fav, 15.0, 32.0, tokens).on_click(cx.listener(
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
                    .gap(px(18.0))
                    .child(render_mode_dot_button(
                        "bar-shuffle",
                        Icon::Shuffle,
                        shuffled,
                        tokens,
                        cx.listener(|this, _, _, cx| this.action_toggle_shuffle(cx)),
                    ))
                    .child(
                        borderless_icon_button("bar-prev", Icon::Prev, 16.0, 32.0, false, tokens)
                            .on_click(cx.listener(|this, _, _, cx| this.action_prev_track(cx))),
                    )
                    .child(
                        div()
                            .id("bar-play")
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded_full()
                            .bg(tokens.accent)
                            .hover(|s| s.opacity(0.90))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx)))
                            .child(icon(
                                if playing { Icon::Pause } else { Icon::Play },
                                14.0,
                                tokens.on_accent,
                            )),
                    )
                    .child(
                        borderless_icon_button("bar-next", Icon::Next, 16.0, 32.0, false, tokens)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_next_track(false, cx);
                            })),
                    )
                    .child(render_mode_dot_button(
                        "bar-repeat",
                        repeat_icon,
                        repeat != RepeatMode::Off,
                        tokens,
                        cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx)),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(480.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        AnyView::from(self.bar_elapsed_label.clone())
                            .cached(cached_fixed(40.0, 16.0)),
                    )
                    .child(AnyView::from(self.scrubber.clone()).cached(cached_flex_h(16.0)))
                    .child(
                        AnyView::from(self.bar_duration_label.clone())
                            .cached(cached_fixed(40.0, 16.0)),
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
        let slider_theme = if self.state.expand_open {
            self.expand_theme_and_palette(cx).0
        } else {
            self.state.theme
        };
        let queue_active = !self.state.expand_open
            && self.state.right_drawer_open
            && self.state.right_tab == RightTab::Queue;
        let lyrics_active = !self.state.expand_open
            && self.state.right_drawer_open
            && self.state.right_tab == RightTab::Lyrics;

        let mut row = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .child(render_volume_group(
                volume,
                slider_theme,
                on_preview,
                on_commit,
                tokens,
                cx,
            ));
        for (id, ic, active, tab) in [
            ("bar-drawer", Icon::Queue, queue_active, RightTab::Queue),
            ("bar-lyrics", Icon::Lyrics, lyrics_active, RightTab::Lyrics),
        ] {
            row = row.child(
                borderless_icon_button(id, ic, 15.0, 32.0, active, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.state.expand_open = false;
                        toggle_drawer_tab(this, tab, cx);
                    },
                )),
            );
        }
        row.child(
            borderless_icon_button(
                "bar-expand",
                Icon::Expand,
                15.0,
                32.0,
                self.state.expand_open,
                tokens,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.state.expand_open = !this.state.expand_open;
                this.focus.focus(window);
                this.sync_leaf_views(cx);
                cx.notify();
            })),
        )
        .into_any_element()
    }
}

fn render_mode_dot_button(
    id: &'static str,
    which: Icon,
    active: bool,
    tokens: &ThemeTokens,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .relative()
        .w(px(32.0))
        .h(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .child(borderless_icon_button(id, which, 16.0, 32.0, active, tokens).on_click(on_click))
        .when(active, |slot| {
            slot.child(
                div()
                    .absolute()
                    .bottom(px(1.0))
                    .w(px(3.0))
                    .h(px(3.0))
                    .rounded_full()
                    .bg(tokens.accent),
            )
        })
        .into_any_element()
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
                .w(px(48.0))
                .h(px(48.0))
                .rounded(px(6.0))
                .bg(tokens.control_fill)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Albums, 16.0, tokens.ink_faint)),
        )
        .child(
            div()
                .text_size(px(12.5))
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
        .mr(px(6.0))
        .child(
            borderless_icon_button("bar-vol-mute", vol_icon, 15.0, 32.0, false, tokens).on_click(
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
    app.sync_leaf_views(cx);
    app.persist_ui_prefs();
    cx.notify();
}
