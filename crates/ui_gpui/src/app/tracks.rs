//! Virtualized `uniform_list` All-Tracks browser.

use crate::app::TimbreApp;
use crate::app::state::format_duration_ms;
use crate::app::widgets::render_equalizer_bars;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, WeakEntity, div, prelude::*, px, uniform_list};
use timbre_client_kernel::{FavoriteKind, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_tracks_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let tracks = self.state.tracks.clone();
        let total = tracks.len();
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback_state == PlaybackState::Playing;
        let fav_set = self.state.favorite_set.clone();
        let scroll = self.tracks_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(46.0))
                    .px(px(20.0))
                    .border_b_1()
                    .border_color(tokens.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.ink_primary)
                            .child("Tracks"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child(format!("{total} songs")),
                    ),
            )
            .child(if total == 0 {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("No mirrored tracks yet"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .p(px(12.0))
                    .child(
                        uniform_list("all-tracks-list", total, move |range, _window, _cx| {
                            let mut rows = Vec::with_capacity(range.len());
                            for idx in range {
                                let Some(track) = tracks.get(idx) else {
                                    continue;
                                };
                                let is_active = active_id.as_ref() == Some(&track.id);
                                let is_fav = fav_set
                                    .contains(&(FavoriteKind::Track, track.id.as_str().to_owned()));
                                rows.push(render_track_list_row(
                                    idx, track, &tracks, is_active, playing, is_fav, tokens, &view,
                                ));
                            }
                            rows
                        })
                        .size_full()
                        .track_scroll(scroll),
                    )
                    .into_any_element()
            })
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "renders one virtualized track row with active equalizer, favorite toggle, and play click"
)]
fn render_track_list_row(
    idx: usize,
    track: &Track,
    all_tracks: &[Track],
    is_active: bool,
    playing: bool,
    is_fav: bool,
    tokens: ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let all_ref = all_tracks.to_vec();
    let v_play = view.clone();
    let v_fav = view.clone();
    let tid = track.id.as_str().to_owned();

    div()
        .id(SharedString::from(format!("trk-row-{idx}")))
        .h(px(38.0))
        .px(px(10.0))
        .rounded(px(2.0))
        .border_l_2()
        .border_color(if is_active {
            tokens.accent
        } else {
            gpui::transparent_black()
        })
        .bg(if is_active {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_play.update(cx, |app, cx| {
                app.action_play_tracks(all_ref.clone(), idx, false, cx);
            });
        })
        .when(is_active, |row| {
            row.child(render_equalizer_bars(playing, tokens))
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_xs()
                .text_color(tokens.ink_primary)
                .truncate()
                .child(track.title.clone()),
        )
        .child(
            div()
                .w(px(180.0))
                .text_xs()
                .text_color(tokens.ink_secondary)
                .truncate()
                .child(track.display_artist.clone()),
        )
        .child(
            div()
                .w(px(180.0))
                .text_xs()
                .text_color(tokens.ink_faint)
                .truncate()
                .child(track.album.clone()),
        )
        .child(
            div()
                .id(SharedString::from(format!("trk-fav-{idx}")))
                .px(px(6.0))
                .text_xs()
                .text_color(if is_fav {
                    tokens.accent
                } else {
                    tokens.ink_faint
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_fav.update(cx, |app, cx| {
                        app.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                    });
                })
                .child(if is_fav { "*" } else { "+" }),
        )
        .child(
            div()
                .w(px(44.0))
                .text_right()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(format_duration_ms(track.duration_ms)),
        )
        .into_any_element()
}
