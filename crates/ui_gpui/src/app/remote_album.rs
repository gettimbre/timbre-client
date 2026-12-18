//! Provider album page: `pa~` focal cover, provider kicker with release type
//! badge, linked artist credits, exact release date, capability-gated play,
//! queue, like, and wave actions, a disc-grouped tracklist, and a label footer.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::remote_tracks::RemoteList;
use crate::app::state::format_meta::{
    format_release_date, format_stream_quality, release_type_badge,
};
use crate::app::state::remote::disc_groups;
use crate::app::state::{format_album_runtime, format_track_count, join_meta_parts};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{primary_icon_button, render_meta_chip, square_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{ArtId, EntityKind, ProviderAlbumPage};

impl TimbreApp {
    pub(crate) fn render_remote_album(
        &self,
        page: &ProviderAlbumPage,
        card_w: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album = &page.album;
        let hero_side = if card_w < 640.0 {
            164.0
        } else if card_w < 860.0 {
            196.0
        } else {
            232.0
        };
        let art_id = album.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
        let cover = render_cover_box(
            art,
            &album.id,
            &album.title,
            hero_side,
            10.0,
            true,
            self.state.theme,
            tokens,
        );

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_end()
                    .gap(px(if card_w < 640.0 { 18.0 } else { 26.0 }))
                    .child(cover)
                    .child(self.render_remote_album_meta(page, tokens, cx)),
            )
            .child(self.render_remote_album_tracks(page, tokens, cx))
            .when_some(
                remote_album_footer(page, tokens),
                gpui::ParentElement::child,
            )
            .into_any_element()
    }

    fn render_remote_album_meta(
        &self,
        page: &ProviderAlbumPage,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album = &page.album;
        let provider = album.id.split_once('~').map_or("", |(p, _)| p);
        let kicker = self
            .state
            .sources
            .provider(provider)
            .map_or_else(|| "Album".to_owned(), |p| p.display_name.clone());
        let badge = release_type_badge(album.meta.album_type.as_deref());
        let date = album
            .meta
            .release_date
            .as_deref()
            .map(format_release_date)
            .or_else(|| album.year.map(|y| y.to_string()))
            .unwrap_or_default();
        let count = album
            .meta
            .track_count
            .and_then(|c| usize::try_from(c).ok())
            .unwrap_or(page.tracks.len());
        let runtime_ms: u64 = page.tracks.iter().filter_map(|t| t.duration_ms).sum();
        let runtime = if runtime_ms > 0 {
            format_album_runtime(runtime_ms)
        } else {
            String::new()
        };
        let facts = join_meta_parts(&[&date, &format_track_count(count), &runtime]);

        div()
            .flex_1()
            .min_w(px(0.0))
            .pb(px(2.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_secondary)
                            .child(kicker),
                    )
                    .when_some(badge, |row, b| {
                        row.child(render_meta_chip(b, false, tokens))
                    }),
            )
            .child(
                div()
                    .text_size(px(32.0))
                    .line_height(px(36.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child(album.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.render_artist_credits(
                        "ral-artist",
                        &album.artists,
                        13.0,
                        tokens,
                        cx,
                    ))
                    .when(!facts.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(px(13.0))
                                .text_color(tokens.ink_secondary)
                                .child(if album.artists.is_empty() {
                                    facts
                                } else {
                                    format!("\u{00b7}  {facts}")
                                }),
                        )
                    }),
            )
            .child(self.render_remote_album_actions(page, tokens, cx))
            .into_any_element()
    }

    fn render_remote_album_actions(
        &self,
        page: &ProviderAlbumPage,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let has_tracks = !page.tracks.is_empty();
        let album = &page.album;
        let wave_provider = self
            .state
            .sources
            .provider_with(&album.id, capability::STATION);
        let (album_id, album_title) = (album.id.clone(), album.title.clone());

        let play = primary_icon_button("ral-play", Icon::Play, "Play", tokens).on_click(
            cx.listener(|this, _, _, cx| {
                let items = this.remote_list_items(RemoteList::Album);
                this.action_play_remote_items(&items, 0, false, cx);
            }),
        );
        let shuffle = square_icon_button("ral-shuffle", Icon::Shuffle, false, tokens)
            .tip("Shuffle album", theme)
            .on_click(cx.listener(|this, _, _, cx| {
                let items = this.remote_list_items(RemoteList::Album);
                this.action_play_remote_items(&items, 0, true, cx);
            }));
        let queue = square_icon_button("ral-queue", Icon::Queue, false, tokens)
            .tip("Add album to queue", theme)
            .on_click(cx.listener(|this, _, _, cx| {
                let items = this.remote_list_items(RemoteList::Album);
                this.action_queue_remote_items(&items, cx);
            }));
        let like = self.remote_like_button("ral-like", album, 36.0, tokens, cx);
        let wave = wave_provider.map(|provider| {
            square_icon_button("ral-wave", Icon::Wave, false, tokens)
                .tip("Start a wave from this album", theme)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_start_station(
                        provider.clone(),
                        Some((album_id.clone(), EntityKind::Album)),
                        format!("Wave from {album_title}"),
                        cx,
                    );
                }))
        });

        div()
            .pt(px(12.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .when(has_tracks, |row| {
                row.child(play).child(shuffle).child(queue)
            })
            .when_some(like, gpui::ParentElement::child)
            .when_some(wave, gpui::ParentElement::child)
            .into_any_element()
    }

    fn render_remote_album_tracks(
        &self,
        page: &ProviderAlbumPage,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album_artists: Vec<&str> = page.album.artists.iter().map(|a| a.id.as_str()).collect();
        let mut list = div().w_full().min_w(px(0.0)).flex().flex_col().gap(px(2.0));
        for (disc, idxs) in disc_groups(&page.tracks) {
            if let Some(disc_no) = disc {
                list = list.child(
                    div()
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .px(px(12.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_secondary)
                        .child(format!("Disc {disc_no}")),
                );
            }
            for (pos, idx) in idxs.into_iter().enumerate() {
                let Some(track) = page.tracks.get(idx) else {
                    continue;
                };
                let num = track
                    .track_number
                    .unwrap_or_else(|| u32::try_from(pos + 1).unwrap_or(u32::MAX));
                let guest_credit = track
                    .artists
                    .iter()
                    .any(|a| !album_artists.contains(&a.id.as_str()));
                list = list.child(self.render_remote_track_row(
                    "ral-tr",
                    idx,
                    num,
                    track,
                    RemoteList::Album,
                    guest_credit,
                    tokens,
                    cx,
                ));
            }
        }
        list.into_any_element()
    }
}

fn remote_album_footer(page: &ProviderAlbumPage, tokens: &ThemeTokens) -> Option<AnyElement> {
    let meta = &page.album.meta;
    let released = meta
        .release_date
        .as_deref()
        .map_or_default(|d| format!("Released {}", format_release_date(d)));
    let label = meta.label.clone().unwrap_or_default();
    let quality = format_stream_quality(meta)
        .or_else(|| {
            page.tracks
                .iter()
                .find_map(|t| format_stream_quality(&t.meta))
        })
        .unwrap_or_default();
    let genres = meta.genres.join(", ");
    let line = join_meta_parts(&[&released, &label, &genres, &quality]);
    (!line.is_empty()).then(|| {
        div()
            .pt(px(6.0))
            .px(px(12.0))
            .text_size(px(12.0))
            .text_color(tokens.ink_faint)
            .child(line)
            .into_any_element()
    })
}
