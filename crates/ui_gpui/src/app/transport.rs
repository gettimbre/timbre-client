//! `76px` bottom transport bar sitting directly on the ambient Acrylic shell
//! with `48x48` cover art, hugging heart, `36px` circular Play/Pause, `16px`
//! transport icons with `3px` active dots, `96px` volume slider, and Queue /
//! Lyrics / Expand controls.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::SourcesUiState;
use crate::app::tooltip::TipExt;
use crate::app::transport_controls::{
    render_idle_transport_meta, render_mode_dot_button, render_volume_group,
};
use crate::app::widgets::{borderless_icon_button, favorite_icon_button, render_meta_chip};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use crate::views::{cached_fixed, cached_flex_h};
use gpui::{AnyElement, AnyView, Context, FontWeight, div, prelude::*};
use timbre_client_core::{RepeatMode, RightTab};
use timbre_client_kernel::{PlaybackState, ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_transport_bar_with_tokens(
        &self,
        bar_theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track = self.playback.active_track();
        let left_meta = self.render_transport_meta(active_track, bar_theme, tokens, cx);
        let center_controls = self.render_transport_center(bar_theme, tokens, cx);
        let right_controls = self.render_transport_right(bar_theme, tokens, cx);

        div()
            .h_full()
            .w_full()
            .flex_shrink_0()
            .px(px(14.0))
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
        &self,
        active_track: Option<&Track>,
        theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(track) = active_track else {
            return render_idle_transport_meta(tokens);
        };
        let cover_img = self.focal_cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
        let fav = self.state.catalog.is_track_favorite(&track.id);
        let tid = track.id.clone();
        let preview = self.state.sources.is_preview_only(&track.id);
        let source_pill = self.active_source_pill(track);
        let subtitle_row = render_transport_subtitle(track, &self.state.sources, tokens, cx);
        let expand_tip = if self.state.expand_open {
            "Close Expand (F)"
        } else {
            "Expand (F)"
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
                    .tip(expand_tip, theme)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_expand(None, window, cx);
                    }))
                    .child(render_cover_box(
                        cover_img,
                        track.art_seed(),
                        &track.album,
                        48.0,
                        8.0,
                        false,
                        theme,
                        tokens,
                    )),
            )
            .child(
                div()
                    .max_w(px(440.0))
                    .flex_shrink_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("bar-title-expand")
                                    .max_w_full()
                                    .min_w(px(0.0))
                                    .flex_shrink_1()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.ink_primary)
                                    .cursor_pointer()
                                    .hover(gpui::Styled::underline)
                                    .tip(expand_tip, theme)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_expand(None, window, cx);
                                    }))
                                    .child_ellipsis(track.title.clone()),
                            )
                            .children(preview.then(|| render_meta_chip("Preview", false, tokens)))
                            .children(
                                source_pill.map(|label| render_meta_chip(label, false, tokens)),
                            ),
                    )
                    .child(subtitle_row),
            )
            .child(
                favorite_icon_button("bar-fav", fav, 15.0, 32.0, tokens)
                    .tip(
                        if fav {
                            "Remove from favorites (L)"
                        } else {
                            "Like (L)"
                        },
                        theme,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_toggle_track_favorite(&tid, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_transport_center(
        &self,
        theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_play = matches!(
            self.state.playback.playback_state,
            PlaybackState::Playing | PlaybackState::Buffering
        );
        let shuffled = self.playback.queue().is_shuffled();
        let repeat = self.playback.queue().repeat_mode();
        let repeat_icon = if repeat == RepeatMode::One {
            Icon::RepeatOne
        } else {
            Icon::Repeat
        };
        let repeat_tip = match repeat {
            RepeatMode::Off => "Repeat: Off",
            RepeatMode::All => "Repeat: All",
            RepeatMode::One => "Repeat: One",
        };

        div()
            .flex_1()
            .max_w(px(640.0))
            .min_w(px(220.0))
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
                        if shuffled { "Shuffle: On" } else { "Shuffle" },
                        shuffled,
                        theme,
                        tokens,
                        cx.listener(|this, _, _, cx| this.action_toggle_shuffle(cx)),
                    ))
                    .child(
                        borderless_icon_button("bar-prev", Icon::Prev, 16.0, 32.0, false, tokens)
                            .tip("Previous (Ctrl+Left)", theme)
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
                            .tip(
                                if active_play {
                                    "Pause (Space)"
                                } else {
                                    "Play (Space)"
                                },
                                theme,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.action_toggle_play(cx)))
                            .child(icon(
                                if active_play { Icon::Pause } else { Icon::Play },
                                14.0,
                                tokens.on_accent,
                            )),
                    )
                    .child(
                        borderless_icon_button("bar-next", Icon::Next, 16.0, 32.0, false, tokens)
                            .tip("Next (Ctrl+Right)", theme)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_next_track(false, cx);
                            })),
                    )
                    .child(render_mode_dot_button(
                        "bar-repeat",
                        repeat_icon,
                        repeat_tip,
                        repeat != RepeatMode::Off,
                        theme,
                        tokens,
                        cx.listener(|this, _, _, cx| this.action_cycle_repeat(cx)),
                    )),
            )
            .child(self.render_transport_scrubber())
            .into_any_element()
    }

    fn render_transport_scrubber(&self) -> AnyElement {
        div()
            .w_full()
            .max_w(px(580.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(AnyView::from(self.bar_elapsed_label.clone()).cached(cached_fixed(40.0, 16.0)))
            .child(AnyView::from(self.scrubber.clone()).cached(cached_flex_h(16.0)))
            .child(AnyView::from(self.bar_duration_label.clone()).cached(cached_fixed(40.0, 16.0)))
            .into_any_element()
    }

    fn render_transport_right(
        &self,
        theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let volume = self.playback.volume();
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
                AnyView::from(self.volume_slider.clone()).cached(cached_fixed(96.0, 18.0)),
                theme,
                tokens,
                cx,
            ));
        for (id, ic, tip, active, tab) in [
            (
                "bar-drawer",
                Icon::Queue,
                "Queue",
                queue_active,
                RightTab::Queue,
            ),
            (
                "bar-lyrics",
                Icon::Lyrics,
                "Lyrics",
                lyrics_active,
                RightTab::Lyrics,
            ),
        ] {
            row = row.child(
                borderless_icon_button(id, ic, 15.0, 32.0, active, tokens)
                    .tip(tip, theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_drawer_tab(tab, cx);
                    })),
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
            .tip(
                if self.state.expand_open {
                    "Close Expand (F)"
                } else {
                    "Expand (F)"
                },
                theme,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_expand(None, window, cx);
            })),
        )
        .into_any_element()
    }
}

fn render_transport_subtitle(
    track: &Track,
    sources: &SourcesUiState,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let artist_name = track.display_artist.trim().to_owned();
    let album_name = track.album.trim().to_owned();
    let (artist_id, album_id) = sources.track_links(track);

    let mut row = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(px(12.5))
        .text_color(tokens.ink_secondary);
    if !artist_name.is_empty() {
        let mut ar = div()
            .id("bar-artist-link")
            .min_w(px(0.0))
            .flex_shrink_1()
            .child_ellipsis(artist_name.clone());
        if let Some(ar_id) = artist_id {
            ar = ar
                .cursor_pointer()
                .hover(|s| s.text_color(tokens.ink_primary).underline())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_artist_link(&ar_id, Some(window), cx);
                }));
        }
        row = row.child(ar);
    }
    if !artist_name.is_empty() && !album_name.is_empty() {
        row = row.child(div().flex_shrink_0().child("\u{00b7}"));
    }
    if !album_name.is_empty() {
        let mut al = div()
            .id("bar-album-link")
            .min_w(px(0.0))
            .flex_shrink_1()
            .child_ellipsis(album_name);
        if let Some(al_id) = album_id {
            al = al
                .cursor_pointer()
                .hover(|s| s.text_color(tokens.ink_primary).underline())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_album_link(&al_id, Some(window), cx);
                }));
        }
        row = row.child(al);
    }
    row.into_any_element()
}
