//! `44px` Album Detail tracklist rows with unpadded tabular `#`, Sonora-style
//! inline favorite heart right after the title, zero-clone `TrackId` queue
//! actions, and shared secondary track rows.

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_equalizer_bars, render_meta_chip,
    with_tnum,
};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, ElementId, FontWeight, div, prelude::*};
use timbre_client_kernel::{Album, PlaybackState, Track, TrackId, Unavailability};

pub(crate) const TRACK_ROW_GROUP: &str = "track-row-grp";

impl TimbreApp {
    pub(crate) fn render_album_track_list(
        &self,
        album: &Album,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track_id = self.playback.active_track().map(|t| t.id.clone());
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let first_disc = tracks.first().map(|t| t.disc_number.unwrap_or(1));
        let show_discs = !album.disc_titles.is_empty()
            || tracks
                .iter()
                .any(|t| Some(t.disc_number.unwrap_or(1)) != first_disc);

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
                active_track_id.as_ref(),
                playing,
                tokens,
                cx,
            ));
        }
        track_list.into_any_element()
    }

    fn render_album_track_row(
        &self,
        idx: usize,
        track: &Track,
        active_track_id: Option<&TrackId>,
        playing: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_active = active_track_id == Some(&track.id);
        let is_fav = self.state.catalog.is_track_favorite(&track.id);
        let num = track
            .track_number
            .unwrap_or_else(|| u32::try_from(idx + 1).unwrap_or(u32::MAX));

        track_row_shell(("al-tr", idx), is_active, tokens)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_source(TrackListSource::AlbumDetail, idx, false, cx);
            }))
            .child(track_row_leading(is_active, playing, num, tokens))
            .child(track_title_with_heart(
                ("al-tr-fav", idx),
                track,
                is_active,
                is_fav,
                14.0,
                None,
                None,
                tokens,
                cx,
            ))
            .child(track_queue_add_btn(("al-tr-q", idx), &track.id, tokens, cx))
            .child(track_row_duration(track.duration_ms, 13.0, tokens))
            .into_any_element()
    }
}

/// Static `(row, fav, queue)` element-id prefixes for [`render_secondary_track_row`].
#[derive(Clone, Copy)]
pub(crate) struct SecondaryRowIds {
    pub(crate) row: &'static str,
    pub(crate) fav: &'static str,
    pub(crate) queue: &'static str,
}

/// Shared active-aware track row with inline heart, hover `+` queue toggle,
/// and tabular duration used by Artists, Favorites, and Playlists views.
#[expect(
    clippy::too_many_arguments,
    reason = "shared track row accepts static id prefixes, index, track, playback source, context label, and tokens"
)]
pub(crate) fn render_secondary_track_row(
    app: &TimbreApp,
    ids: SecondaryRowIds,
    idx: usize,
    track: &Track,
    source: TrackListSource,
    context_col: String,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let is_active = app
        .playback
        .active_track()
        .is_some_and(|t| t.id == track.id);
    let playing = app.state.playback.playback_state == PlaybackState::Playing;
    let active_loaded = is_active && (app.state.playback.engine_has_track || playing);
    let is_fav = app.state.catalog.is_track_favorite(&track.id);
    let provider_badge = app.state.sources.provider_badge_label(&track.id);
    let unavailability = app.state.track_row_unavailability(&track.id, active_loaded);
    let num = u32::try_from(idx + 1).unwrap_or(u32::MAX);

    track_row_shell((ids.row, idx), is_active, tokens)
        .when(unavailability.is_some(), |row| row.opacity(0.55))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_play_source(source, idx, false, cx);
        }))
        .child(track_row_leading(is_active, playing, num, tokens))
        .child(track_title_with_heart(
            (ids.fav, idx),
            track,
            is_active,
            is_fav,
            13.5,
            provider_badge.as_deref(),
            unavailability,
            tokens,
            cx,
        ))
        .when(!context_col.trim().is_empty(), |row| {
            row.child(
                div()
                    .max_w(px(180.0))
                    .min_w(px(0.0))
                    .flex_shrink_1()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(context_col),
            )
        })
        .child(track_queue_add_btn((ids.queue, idx), &track.id, tokens, cx))
        .child(track_row_duration(track.duration_ms, 12.5, tokens))
        .into_any_element()
}

pub(crate) fn track_row_shell(
    id: impl Into<ElementId>,
    is_active: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let active_bg = tokens.accent_soft_fill;
    let hover_bg = tokens.hover_fill;
    div()
        .id(id)
        .group(TRACK_ROW_GROUP)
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

pub(crate) fn track_row_leading(
    is_active: bool,
    playing: bool,
    num: u32,
    tokens: &ThemeTokens,
) -> AnyElement {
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
    reason = "renders track title, optional remote source/availability badges, and inline favorite button"
)]
fn track_title_with_heart(
    heart_id: impl Into<ElementId>,
    track: &Track,
    is_active: bool,
    is_fav: bool,
    title_px: f32,
    provider_badge: Option<&str>,
    unavailability: Option<Unavailability>,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tid_fav = track.id.clone();
    let heart_btn = favorite_icon_button(heart_id, is_fav, 14.0, 24.0, tokens);
    let inline_heart = if is_fav {
        heart_btn
    } else {
        heart_btn
            .opacity(0.0)
            .group_hover(TRACK_ROW_GROUP, |s| s.opacity(1.0))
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
                .flex_shrink_1()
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
        .when_some(provider_badge, |row, label| {
            row.child(render_meta_chip(label.to_owned(), false, tokens))
        })
        .when_some(unavailability, |row, reason| {
            row.child(render_meta_chip(reason.badge_label(), true, tokens))
        })
        .child(inline_heart.on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_toggle_track_favorite(&tid_fav, cx);
        })))
        .into_any_element()
}

fn track_queue_add_btn(
    id: impl Into<ElementId>,
    track_id: &TrackId,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let tid = track_id.clone();
    borderless_icon_button(id, Icon::Plus, 14.0, 28.0, false, tokens)
        .opacity(0.0)
        .group_hover(TRACK_ROW_GROUP, |s| s.opacity(1.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_add_track_id_to_queue(tid.clone(), cx);
        }))
        .into_any_element()
}

pub(crate) fn track_row_duration(
    duration_ms: u64,
    font_px: f32,
    tokens: &ThemeTokens,
) -> AnyElement {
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
