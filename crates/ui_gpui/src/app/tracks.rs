//! Virtualized `uniform_list` All-Tracks browser with fixed `#`/equalizer
//! column, soft `8px` tinted active row, hover queue action, and coral hearts.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{borderless_icon_button, favorite_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{
    AnyElement, Context, FontWeight, SharedString, WeakEntity, div, prelude::*, px, uniform_list,
};
use timbre_client_kernel::{FavoriteKind, PlaybackState, Track};

impl TimbreApp {
    pub(crate) fn render_tracks_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let total = self.state.tracks.len();
        let show_artist = self
            .state
            .tracks
            .iter()
            .any(|t| !t.display_artist.trim().is_empty());
        let active_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback_state == PlaybackState::Playing;
        let scroll = self.tracks_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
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
                    .px(px(28.0))
                    .pt(px(6.0))
                    .pb(px(14.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(render_tracks_table_header(show_artist, &tokens))
                    .child(div().h(px(4.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .child(
                                uniform_list("all-tracks-list", total, move |range, _, cx| {
                                    let Some(app_entity) = view.upgrade() else {
                                        return Vec::new();
                                    };
                                    let app_ref = app_entity.read(cx);
                                    let mut rows = Vec::with_capacity(range.len());
                                    for idx in range {
                                        let Some(track) = app_ref.state.tracks.get(idx) else {
                                            continue;
                                        };
                                        let lead = if active_id.as_ref() == Some(&track.id) {
                                            if playing {
                                                TrackLead::ActivePlaying
                                            } else {
                                                TrackLead::ActivePaused
                                            }
                                        } else {
                                            TrackLead::Number
                                        };
                                        let is_fav = app_ref.state.favorite_set.contains(&(
                                            FavoriteKind::Track,
                                            track.id.as_str().to_owned(),
                                        ));
                                        let cfg = TrackRowConfig {
                                            lead,
                                            show_artist,
                                            is_fav,
                                        };
                                        rows.push(render_track_list_row(
                                            idx, track, cfg, &tokens, &view,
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

fn render_tracks_table_header(show_artist: bool, tokens: &ThemeTokens) -> AnyElement {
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
        .when(show_artist, |row| {
            row.child(div().w(px(160.0)).flex_shrink_0().child("ARTIST"))
        })
        .child(div().w(px(180.0)).flex_shrink_0().child("ALBUM"))
        .child(div().w(px(64.0)).flex_shrink_0())
        .child(div().w(px(56.0)).flex_shrink_0().text_right().child("TIME"))
        .into_any_element()
}

#[derive(Clone, Copy)]
enum TrackLead {
    Number,
    ActivePlaying,
    ActivePaused,
}

#[derive(Clone, Copy)]
struct TrackRowConfig {
    lead: TrackLead,
    show_artist: bool,
    is_fav: bool,
}

fn render_track_list_row(
    idx: usize,
    track: &Track,
    cfg: TrackRowConfig,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let TrackRowConfig {
        lead,
        show_artist,
        is_fav,
    } = cfg;
    let is_active = !matches!(lead, TrackLead::Number);
    let v_play = view.clone();
    let group_name = SharedString::from(format!("trk-grp-{idx}"));
    let actions = render_track_list_actions(idx, track, is_fav, group_name.clone(), tokens, view);
    let leading = match lead {
        TrackLead::ActivePlaying => render_equalizer_bars(true, tokens).into_any_element(),
        TrackLead::ActivePaused => render_equalizer_bars(false, tokens).into_any_element(),
        TrackLead::Number => div()
            .text_xs()
            .text_color(tokens.ink_faint)
            .child(format!("{:02}", idx + 1))
            .into_any_element(),
    };

    div()
        .id(SharedString::from(format!("trk-row-{idx}")))
        .group(group_name)
        .w_full()
        .h(px(44.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(if is_active {
            tokens.accent_soft_fill
        } else {
            gpui::transparent_black()
        })
        .hover(|s| {
            s.bg(if is_active {
                tokens.accent_soft_fill
            } else {
                tokens.hover_fill
            })
        })
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_play.update(cx, |app, cx| play_tracks_window(app, idx, cx));
        })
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
                .text_size(px(13.5))
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(tokens.ink_primary)
                .child_ellipsis(track.title.clone()),
        )
        .when(show_artist, |row| {
            row.child(
                div()
                    .w(px(160.0))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(track.display_artist.clone()),
            )
        })
        .child(
            div()
                .w(px(180.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child_ellipsis(track.album.clone()),
        )
        .child(actions)
        .child(
            div()
                .w(px(56.0))
                .flex_shrink_0()
                .text_right()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(format_duration_ms(track.duration_ms)),
        )
        .into_any_element()
}

fn play_tracks_window(app: &mut TimbreApp, idx: usize, cx: &mut Context<TimbreApp>) {
    let len = app.state.tracks.len();
    let start = idx.saturating_sub(50);
    let end = start.saturating_add(500).min(len);
    let window = app
        .state
        .tracks
        .get(start..end)
        .map_or_default(<[Track]>::to_vec);
    let rel_idx = idx.saturating_sub(start);
    app.action_play_tracks(window, rel_idx, false, cx);
}

fn render_track_list_actions(
    idx: usize,
    track: &Track,
    is_fav: bool,
    group_name: SharedString,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let tr_add = track.clone();
    let v_add = view.clone();
    let v_fav = view.clone();
    let tid = track.id.as_str().to_owned();

    div()
        .w(px(64.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(
            borderless_icon_button(
                SharedString::from(format!("trk-q-{idx}")),
                Icon::Plus,
                13.0,
                26.0,
                false,
                tokens,
            )
            .opacity(0.0)
            .group_hover(group_name, |s| s.opacity(1.0))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = v_add.update(cx, |app, cx| {
                    app.action_add_to_queue(tr_add.clone(), cx);
                });
            }),
        )
        .child(
            favorite_icon_button(
                SharedString::from(format!("trk-fav-{idx}")),
                is_fav,
                14.0,
                26.0,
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
