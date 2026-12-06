//! Airy `8px` Lumina Stage tracklist rows for Album Detail and shared
//! secondary rows for Artists and Playlists with zero harsh vertical bars.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{borderless_icon_button, favorite_icon_button, render_equalizer_bars};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use std::collections::HashSet;
use timbre_client_kernel::{Album, FavoriteKind, PlaybackState, Track, TrackId};

impl TimbreApp {
    pub(crate) fn render_album_track_list(
        &self,
        album: &Album,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback_state == PlaybackState::Playing;
        let distinct_discs: usize = tracks
            .iter()
            .map(|t| t.disc_number.unwrap_or(1))
            .collect::<HashSet<_>>()
            .len();
        let show_discs = distinct_discs > 1 || !album.disc_titles.is_empty();

        let mut track_list = div().w_full().min_w(px(0.0)).flex().flex_col().gap(px(3.0));
        let mut last_disc: Option<u32> = None;

        for (idx, track) in tracks.iter().enumerate() {
            let disc_no = track.disc_number.unwrap_or(1);
            if show_discs && last_disc != Some(disc_no) {
                last_disc = Some(disc_no);
                let subtitle = album
                    .disc_titles
                    .iter()
                    .find(|d| d.disc == disc_no)
                    .map_or_else(
                        || format!("Disc {disc_no}"),
                        |d| format!("Disc {disc_no} - {}", d.title),
                    );
                track_list = track_list.child(
                    div()
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .px(px(14.0))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_faint)
                        .child(subtitle),
                );
            }
            track_list = track_list.child(self.render_album_track_row(
                idx,
                track,
                tracks,
                active_track_id.as_ref(),
                playing,
                tokens,
                cx,
            ));
        }
        track_list.into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "renders one album track row with active equalizer, queue, and favorite icons"
    )]
    fn render_album_track_row(
        &self,
        idx: usize,
        track: &Track,
        tracks: &[Track],
        active_track_id: Option<&TrackId>,
        playing: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_active = active_track_id == Some(&track.id);
        let is_fav = self.is_favorite(FavoriteKind::Track, track.id.as_str());
        let all_tracks = tracks.to_vec();
        let num = track
            .track_number
            .unwrap_or_else(|| u32::try_from(idx + 1).unwrap_or(u32::MAX));
        let num_label = format!("{num:02}");
        let leading = if is_active {
            render_equalizer_bars(playing, tokens).into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(num_label)
                .into_any_element()
        };
        let group_name = SharedString::from(format!("al-tr-grp-{idx}"));
        let row_actions =
            render_track_row_actions("al-tr", idx, track, is_fav, group_name.clone(), tokens, cx);

        div()
            .id(SharedString::from(format!("al-tr-{idx}")))
            .group(group_name)
            .w_full()
            .h(px(46.0))
            .px(px(14.0))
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
            .gap(px(14.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_tracks(all_tracks.clone(), idx, false, cx);
            }))
            .child(
                div()
                    .w(px(24.0))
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
            .child(row_actions)
            .child(
                div()
                    .w(px(56.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_xs()
                    .text_color(tokens.ink_secondary)
                    .child(format_duration_ms(track.duration_ms)),
            )
            .into_any_element()
    }
}

/// Shared active-aware track row with hover `+` queue and coral favorite toggle
/// used by Artists and Playlists views.
#[expect(
    clippy::too_many_arguments,
    reason = "shared track row accepts id prefix, index, track, queue, secondary context label, and tokens"
)]
pub(crate) fn render_secondary_track_row(
    app: &TimbreApp,
    prefix: &'static str,
    idx: usize,
    track: &Track,
    queue: &[Track],
    context_col: String,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let is_active = app
        .playback
        .active_track()
        .is_some_and(|t| t.id == track.id);
    let playing = app.state.playback_state == PlaybackState::Playing;
    let is_fav = app.is_favorite(FavoriteKind::Track, track.id.as_str());
    let play_queue = queue.to_vec();
    let leading = if is_active {
        render_equalizer_bars(playing, tokens).into_any_element()
    } else {
        div()
            .text_xs()
            .text_color(tokens.ink_faint)
            .child(format!("{:02}", idx + 1))
            .into_any_element()
    };
    let group_name = SharedString::from(format!("{prefix}-grp-{idx}"));
    let actions =
        render_track_row_actions(prefix, idx, track, is_fav, group_name.clone(), tokens, cx);

    div()
        .id(SharedString::from(format!("{prefix}-{idx}")))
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
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_play_tracks(play_queue.clone(), idx, false, cx);
        }))
        .child(
            div()
                .w(px(24.0))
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
                .w(px(180.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(tokens.ink_secondary)
                .child_ellipsis(context_col),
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

fn render_track_row_actions(
    prefix: &'static str,
    idx: usize,
    track: &Track,
    is_fav: bool,
    group_name: SharedString,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tr_add = track.clone();
    let tid_fav = track.id.as_str().to_owned();
    div()
        .w(px(64.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(
            borderless_icon_button(
                SharedString::from(format!("{prefix}-q-{idx}")),
                Icon::Plus,
                13.0,
                26.0,
                false,
                tokens,
            )
            .opacity(0.0)
            .group_hover(group_name, |s| s.opacity(1.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.action_add_to_queue(tr_add.clone(), cx);
            })),
        )
        .child(
            favorite_icon_button(
                SharedString::from(format!("{prefix}-fav-{idx}")),
                is_fav,
                14.0,
                26.0,
                tokens,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.action_toggle_favorite(FavoriteKind::Track, tid_fav.clone(), cx);
            })),
        )
        .into_any_element()
}
