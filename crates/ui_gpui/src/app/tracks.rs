//! Virtualized `uniform_list` All-Tracks browser with fixed `#`/equalizer
//! column, aligned table header, full-width rows, and `2x18` active tick.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_duration_ms, format_track_count};
use crate::app::widgets::{active_row_tick, borderless_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{
    AnyElement, Context, FontWeight, SharedString, WeakEntity, div, prelude::*, px, uniform_list,
};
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
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(28.0))
                    .pt(px(18.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(tokens.line)
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child("Tracks"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child(format_track_count(total)),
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
                    .w_full()
                    .px(px(20.0))
                    .pt(px(8.0))
                    .pb(px(10.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(render_tracks_table_header(&tokens))
                    .child(div().h(px(4.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .child(
                                uniform_list("all-tracks-list", total, move |range, _, _| {
                                    let mut rows = Vec::with_capacity(range.len());
                                    for idx in range {
                                        let Some(track) = tracks.get(idx) else {
                                            continue;
                                        };
                                        let is_active = active_id.as_ref() == Some(&track.id);
                                        let is_fav = fav_set.contains(&(
                                            FavoriteKind::Track,
                                            track.id.as_str().to_owned(),
                                        ));
                                        rows.push(render_track_list_row(
                                            idx, track, &tracks, is_active, playing, is_fav,
                                            &tokens, &view,
                                        ));
                                    }
                                    rows
                                })
                                .size_full()
                                .track_scroll(scroll),
                            ),
                    )
                    .into_any_element()
            })
    }
}

fn render_tracks_table_header(tokens: &ThemeTokens) -> AnyElement {
    div()
        .w_full()
        .h(px(30.0))
        .px(px(12.0))
        .border_b_1()
        .border_color(tokens.line)
        .flex()
        .items_center()
        .gap(px(12.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_faint)
        .child(div().w(px(28.0)).flex_shrink_0().text_center().child("#"))
        .child(div().flex_1().min_w(px(0.0)).child("TITLE"))
        .child(div().w(px(160.0)).child("ARTIST"))
        .child(div().w(px(180.0)).child("ALBUM"))
        .child(div().w(px(52.0)).flex_shrink_0())
        .child(div().w(px(48.0)).flex_shrink_0().text_right().child("TIME"))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "renders one virtualized track row with active equalizer, queue, favorite toggle, and play click"
)]
fn render_track_list_row(
    idx: usize,
    track: &Track,
    all_tracks: &[Track],
    is_active: bool,
    playing: bool,
    is_fav: bool,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let all_ref = all_tracks.to_vec();
    let v_play = view.clone();
    let actions = render_track_list_actions(idx, track, is_fav, tokens, view);
    let leading = if is_active {
        render_equalizer_bars(playing, tokens).into_any_element()
    } else {
        div()
            .text_xs()
            .text_color(tokens.ink_faint)
            .child(format!("{}", idx + 1))
            .into_any_element()
    };

    div()
        .id(SharedString::from(format!("trk-row-{idx}")))
        .relative()
        .w_full()
        .h(px(40.0))
        .px(px(12.0))
        .rounded(px(2.0))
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
        .child(active_row_tick(40.0, is_active, tokens))
        .child(
            div()
                .w(px(28.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(leading),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.0))
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(tokens.ink_primary)
                .child_ellipsis(track.title.clone()),
        )
        .child(
            div()
                .w(px(160.0))
                .text_xs()
                .text_color(tokens.ink_secondary)
                .child_ellipsis(track.display_artist.clone()),
        )
        .child(
            div()
                .w(px(180.0))
                .text_xs()
                .text_color(tokens.ink_faint)
                .child_ellipsis(track.album.clone()),
        )
        .child(actions)
        .child(
            div()
                .w(px(48.0))
                .flex_shrink_0()
                .text_right()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(format_duration_ms(track.duration_ms)),
        )
        .into_any_element()
}

fn render_track_list_actions(
    idx: usize,
    track: &Track,
    is_fav: bool,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let tr_add = track.clone();
    let v_add = view.clone();
    let v_fav = view.clone();
    let tid = track.id.as_str().to_owned();

    div()
        .w(px(52.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.0))
        .child(
            borderless_icon_button(
                SharedString::from(format!("trk-q-{idx}")),
                Icon::Plus,
                13.0,
                24.0,
                false,
                tokens,
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = v_add.update(cx, |app, cx| {
                    app.action_add_to_queue(tr_add.clone(), cx);
                });
            }),
        )
        .child(
            borderless_icon_button(
                SharedString::from(format!("trk-fav-{idx}")),
                if is_fav { Icon::HeartFill } else { Icon::Heart },
                14.0,
                24.0,
                is_fav,
                tokens,
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = v_fav.update(cx, |app, cx| {
                    app.action_toggle_favorite(FavoriteKind::Track, tid.clone(), cx);
                });
            }),
        )
        .into_any_element()
}
