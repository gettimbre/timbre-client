//! Borderless Artists detail header (`72px` circular avatar from the first
//! covered album, `30px` bold name, album/song count meta, and inline `Play` +
//! `Shuffle` buttons).

use crate::app::TimbreApp;
use crate::app::actions_playback::TrackListSource;
use crate::app::art_cache::ArtSize;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_album_count, format_track_count, join_meta_parts};
use crate::app::widgets::{primary_icon_button, secondary_icon_button, with_tnum};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, RenderImage, div, img, prelude::*};
use std::sync::Arc;
use timbre_client_kernel::{ArtistDetail, Track};

impl TimbreApp {
    pub(crate) fn render_artist_detail_header(
        &self,
        detail: &ArtistDetail,
        tracks: &[Track],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let avatar_art: Option<Arc<RenderImage>> = detail
            .albums
            .items
            .iter()
            .find_map(|al| al.cover_art_id.as_ref())
            .and_then(|art_id| self.cover_image(Some(art_id), ArtSize::Thumb, cx));

        let artist_title = artist_display_name(&detail.artist.name);
        let album_count_str = format_album_count(detail.albums.items.len());
        let track_count_str = format_track_count(tracks.len());
        let meta_str = join_meta_parts(&[&album_count_str, &track_count_str]);
        let has_tracks = !tracks.is_empty();

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(20.0))
            .child(render_artist_avatar(avatar_art, tokens))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(30.0))
                            .line_height(px(34.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(artist_title),
                    )
                    .child(
                        with_tnum(div().text_size(px(13.0)).text_color(tokens.ink_secondary))
                            .child(meta_str),
                    )
                    .when(has_tracks, |col| {
                        col.child(
                            div()
                                .pt(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    primary_icon_button("ar-play-all", Icon::Play, "Play", tokens)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.action_play_source(
                                                TrackListSource::ArtistTracks,
                                                0,
                                                false,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    secondary_icon_button(
                                        "ar-shf-all",
                                        Icon::Shuffle,
                                        "Shuffle",
                                        false,
                                        tokens,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.action_play_source(
                                                TrackListSource::ArtistTracks,
                                                0,
                                                true,
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn render_artist_avatar(render_img: Option<Arc<RenderImage>>, tokens: &ThemeTokens) -> AnyElement {
    let base = div()
        .w(px(72.0))
        .h(px(72.0))
        .flex_shrink_0()
        .rounded_full()
        .overflow_hidden()
        .relative()
        .bg(tokens.control_fill)
        .flex()
        .items_center()
        .justify_center();

    let filled = if let Some(img_ref) = render_img {
        base.child(
            img(img_ref)
                .w(px(72.0))
                .h(px(72.0))
                .rounded_full()
                .object_fit(gpui::ObjectFit::Cover),
        )
    } else {
        base.child(icon(Icon::Artists, 26.0, tokens.ink_faint))
    };

    filled
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .border_1()
                .border_color(tokens.surface_line),
        )
        .into_any_element()
}

pub(crate) fn artist_display_name(raw: &str) -> String {
    if raw.trim().is_empty() {
        "Unknown Artist".to_owned()
    } else {
        raw.to_owned()
    }
}
