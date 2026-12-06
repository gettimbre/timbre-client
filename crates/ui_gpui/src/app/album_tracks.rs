//! `44px` Album Detail tracklist rows with unpadded tabular `#`, Sonora-style
//! inline favorite heart right after the title, and shared secondary track rows.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_equalizer_bars, with_tnum,
};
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

        let mut track_list = div().w_full().min_w(px(0.0)).flex().flex_col().gap(px(2.0));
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
                        .px(px(12.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_secondary)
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
        reason = "renders one album track row with active equalizer, inline heart, queue add, and duration"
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
        let group_name = SharedString::from(format!("al-tr-grp-{idx}"));

        track_row_shell(
            SharedString::from(format!("al-tr-{idx}")),
            group_name.clone(),
            is_active,
            tokens,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_play_tracks(all_tracks.clone(), idx, false, cx);
        }))
        .child(track_row_leading(is_active, playing, num, tokens))
        .child(track_title_with_heart(
            SharedString::from(format!("al-tr-fav-{idx}")),
            track,
            is_active,
            is_fav,
            14.0,
            group_name.clone(),
            tokens,
            cx,
        ))
        .child(track_queue_add_btn(
            SharedString::from(format!("al-tr-q-{idx}")),
            track,
            group_name,
            tokens,
            cx,
        ))
        .child(track_row_duration(track.duration_ms, 13.0, tokens))
        .into_any_element()
    }
}

/// Shared active-aware track row with inline heart, hover `+` queue toggle,
/// and tabular duration used by Artists, Favorites, and Playlists views.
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
    let num = u32::try_from(idx + 1).unwrap_or(u32::MAX);
    let group_name = SharedString::from(format!("{prefix}-grp-{idx}"));

    track_row_shell(
        SharedString::from(format!("{prefix}-{idx}")),
        group_name.clone(),
        is_active,
        tokens,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.action_play_tracks(play_queue.clone(), idx, false, cx);
    }))
    .child(track_row_leading(is_active, playing, num, tokens))
    .child(track_title_with_heart(
        SharedString::from(format!("{prefix}-fav-{idx}")),
        track,
        is_active,
        is_fav,
        13.5,
        group_name.clone(),
        tokens,
        cx,
    ))
    .child(
        div()
            .w(px(180.0))
            .flex_shrink_0()
            .text_size(px(12.5))
            .text_color(tokens.ink_secondary)
            .child_ellipsis(context_col),
    )
    .child(track_queue_add_btn(
        SharedString::from(format!("{prefix}-q-{idx}")),
        track,
        group_name,
        tokens,
        cx,
    ))
    .child(track_row_duration(track.duration_ms, 12.5, tokens))
    .into_any_element()
}

fn track_row_shell(
    id: SharedString,
    group_name: SharedString,
    is_active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let active_bg = tokens.accent_soft_fill;
    let hover_bg = tokens.hover_fill;
    div()
        .id(id)
        .group(group_name)
        .w_full()
        .h(px(44.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(if is_active {
            active_bg
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| s.bg(if is_active { active_bg } else { hover_bg }))
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
}

fn track_row_leading(is_active: bool, playing: bool, num: u32, tokens: &ThemeTokens) -> AnyElement {
    let leading = if is_active {
        render_equalizer_bars(playing, tokens).into_any_element()
    } else {
        with_tnum(div().text_size(px(13.0)).text_color(tokens.ink_faint))
            .child(format!("{num}"))
            .into_any_element()
    };
    div()
        .w(px(24.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(leading)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "inline favorite heart sits directly beside variable-width track title"
)]
fn track_title_with_heart(
    heart_id: SharedString,
    track: &Track,
    is_active: bool,
    is_fav: bool,
    title_px: f32,
    group_name: SharedString,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tid_fav = track.id.as_str().to_owned();
    let heart_btn = favorite_icon_button(heart_id, is_fav, 14.0, 24.0, tokens);
    let inline_heart = if is_fav {
        heart_btn
    } else {
        heart_btn
            .opacity(0.0)
            .group_hover(group_name, |s| s.opacity(1.0))
    };

    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .min_w(px(0.0))
                .flex_shrink()
                .text_size(px(title_px))
                .font_weight(if is_active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_active {
                    tokens.accent
                } else {
                    tokens.ink_primary
                })
                .child_ellipsis(track.title.clone()),
        )
        .child(inline_heart.on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_toggle_favorite(FavoriteKind::Track, tid_fav.clone(), cx);
        })))
        .into_any_element()
}

fn track_queue_add_btn(
    id: SharedString,
    track: &Track,
    group_name: SharedString,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tr_add = track.clone();
    borderless_icon_button(id, Icon::Plus, 14.0, 28.0, false, tokens)
        .opacity(0.0)
        .group_hover(group_name, |s| s.opacity(1.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_add_to_queue(tr_add.clone(), cx);
        }))
        .into_any_element()
}

fn track_row_duration(duration_ms: u64, font_px: f32, tokens: &ThemeTokens) -> AnyElement {
    with_tnum(
        div()
            .w(px(48.0))
            .flex_shrink_0()
            .text_right()
            .text_size(px(font_px))
            .text_color(tokens.ink_faint),
    )
    .child(format_duration_ms(duration_ms))
    .into_any_element()
}
