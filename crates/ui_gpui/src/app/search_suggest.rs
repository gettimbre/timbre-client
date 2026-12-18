//! Album-diverse suggested tracks list shown in the Search landing state when
//! the query is empty and `All` filter is active, replacing the static empty
//! placeholder whenever the library has tracks.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_duration_ms, join_meta_parts};
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_equalizer_bars_colored, section_heading,
    with_tnum,
};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, point, prelude::*};
use timbre_client_kernel::{PlaybackState, ThemeMode, Track, TrackId};

const SUGGEST_ROW_GROUP: &str = "srch-sug-grp";

impl TimbreApp {
    /// Render the Search landing suggested-tracks list, falling back to the
    /// empty-library placeholder when no mirrored tracks exist yet.
    pub(crate) fn render_search_suggested(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.state.catalog.tracks.is_empty() {
            return Self::render_search_idle_card(tokens);
        }
        self.state.catalog.ensure_suggested_tracks();
        let ids = self.state.catalog.suggested_track_ids.clone();
        if ids.is_empty() {
            return Self::render_search_idle_card(tokens);
        }

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(section_heading("Suggested tracks", tokens))
            .child(
                div()
                    .id("srch-suggest-refresh")
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.catalog.refresh_suggested_tracks();
                        this.search_scroll.set_offset(point(px(0.0), px(0.0)));
                        this.trigger_search_motion();
                        cx.notify();
                    }))
                    .child(icon(Icon::Shuffle, 12.0, tokens.ink_secondary))
                    .child("Refresh"),
            );

        let active_track_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let theme = self.state.theme;

        let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, tid) in ids.iter().enumerate() {
            let Some(track) = self.state.catalog.track_by_id(tid).cloned() else {
                continue;
            };
            let is_active = active_track_id.as_ref() == Some(&track.id);
            rows = rows.child(
                self.render_suggested_row(idx, &track, is_active, playing, theme, tokens, cx),
            );
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(header)
            .child(rows)
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "suggested row combines index, track metadata, active/playing flags, theme, and tokens"
    )]
    fn render_suggested_row(
        &self,
        idx: usize,
        track: &Track,
        is_active: bool,
        playing: bool,
        theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = self.cover_image(track.cover_art_id.as_ref(), ArtSize::Mini, cx);
        let is_fav = self.state.catalog.is_track_favorite(&track.id);
        let sub = join_meta_parts(&[&track.display_artist, &track.album]);
        let row_bg = if is_active {
            tokens.accent_soft_fill
        } else {
            gpui::transparent_black()
        };
        let hover_bg = if is_active {
            tokens.accent_soft_fill
        } else {
            tokens.hover_fill
        };
        let title_color = if is_active {
            tokens.accent
        } else {
            tokens.ink_primary
        };

        let cover = render_suggested_cover(track, art, is_active, playing, theme, tokens);
        let actions = render_suggested_actions(idx, track, is_fav, tokens, cx);
        let play_tid = track.id.clone();

        div()
            .id(("srch-sug", idx))
            .group(SUGGEST_ROW_GROUP)
            .w_full()
            .h(px(52.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(row_bg)
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .gap(px(12.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_suggested_track(&play_tid, cx);
            }))
            .child(cover)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(title_color)
                            .child_ellipsis(track.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            )
            .child(actions)
            .when(track.duration_ms > 0, |r| {
                r.child(
                    with_tnum(
                        div()
                            .w(px(44.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_xs()
                            .text_color(tokens.ink_faint),
                    )
                    .child(format_duration_ms(track.duration_ms)),
                )
            })
            .into_any_element()
    }

    pub(crate) fn action_play_suggested_track(
        &mut self,
        track_id: &TrackId,
        cx: &mut Context<Self>,
    ) {
        let tracks: Vec<Track> = self
            .state
            .catalog
            .suggested_track_ids
            .iter()
            .filter_map(|id| self.state.catalog.track_by_id(id).cloned())
            .collect();
        if let Some(start_index) = tracks.iter().position(|t| &t.id == track_id) {
            self.action_play_tracks(tracks, start_index, false, cx);
        }
    }
}

fn render_suggested_actions(
    idx: usize,
    track: &Track,
    is_fav: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tid_add = track.id.clone();
    let tid_fav = track.id.clone();
    let heart_btn = favorite_icon_button(("srch-sug-fav", idx), is_fav, 14.0, 26.0, tokens);
    let heart_el = if is_fav {
        heart_btn
    } else {
        heart_btn
            .opacity(0.0)
            .group_hover(SUGGEST_ROW_GROUP, |s| s.opacity(1.0))
    };

    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(
            borderless_icon_button(("srch-sug-q", idx), Icon::Plus, 14.0, 26.0, false, tokens)
                .opacity(0.0)
                .group_hover(SUGGEST_ROW_GROUP, |s| s.opacity(1.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.action_add_track_id_to_queue(tid_add.clone(), cx);
                })),
        )
        .child(heart_el.on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_toggle_track_favorite(&tid_fav, cx);
        })))
        .into_any_element()
}

fn render_suggested_cover(
    track: &Track,
    art: Option<std::sync::Arc<gpui::RenderImage>>,
    is_active: bool,
    playing: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> AnyElement {
    let base = render_cover_box(
        art,
        track.art_seed(),
        &track.album,
        36.0,
        5.0,
        false,
        theme,
        tokens,
    );
    let scrim_fg = if theme == ThemeMode::Light {
        gpui::white()
    } else {
        tokens.accent
    };
    let overlay = if is_active {
        div()
            .absolute()
            .inset_0()
            .rounded(px(5.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.52))
            .flex()
            .items_center()
            .justify_center()
            .child(render_equalizer_bars_colored(playing, scrim_fg))
    } else {
        div()
            .absolute()
            .inset_0()
            .rounded(px(5.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.45))
            .opacity(0.0)
            .group_hover(SUGGEST_ROW_GROUP, |s| s.opacity(1.0))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Play, 13.0, gpui::white()))
    };

    div()
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink_0()
        .relative()
        .child(base)
        .child(overlay)
        .into_any_element()
}
