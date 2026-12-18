//! Provider artist page: circular `pa~` avatar, biography, top tracks,
//! discography (`remote_artist_parts.rs`), and similar artists that open
//! their own pages.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::artists_header::artist_display_name;
use crate::app::ellipsis::EllipsisExt;
use crate::app::remote_tracks::RemoteList;
use crate::app::state::remote::split_discography;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{primary_icon_button, square_icon_button, titled_section};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, img, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{ArtId, EntityKind, ProviderArtistPage, ProviderItem};

const TOP_TRACKS: usize = 10;

impl TimbreApp {
    pub(crate) fn render_remote_artist(
        &self,
        page: &ProviderArtistPage,
        discography_sample: Option<(f32, f32)>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut col = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(28.0))
            .child(self.render_remote_artist_header(page, tokens, cx));
        if !page.top_tracks.is_empty() {
            let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
            for (idx, track) in page.top_tracks.iter().take(TOP_TRACKS).enumerate() {
                let num = u32::try_from(idx + 1).unwrap_or(u32::MAX);
                rows = rows.child(self.render_remote_track_row(
                    "rar-top",
                    idx,
                    num,
                    track,
                    RemoteList::ArtistTop,
                    false,
                    tokens,
                    cx,
                ));
            }
            col = col.child(titled_section(
                "Top tracks",
                rows.into_any_element(),
                10.0,
                tokens,
            ));
        }
        if !page.albums.is_empty() {
            col = col.child(self.render_discography(page, discography_sample, tokens, cx));
        }
        if !page.similar.is_empty() {
            col = col.child(titled_section(
                "Similar artists",
                self.render_similar_artists(&page.similar, tokens, cx),
                12.0,
                tokens,
            ));
        }
        col.into_any_element()
    }

    fn render_remote_artist_header(
        &self,
        page: &ProviderArtistPage,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let artist = &page.artist;
        let theme = self.state.theme;
        let avatar = self.remote_avatar(artist, 96.0, tokens, cx);
        let (albums, singles) = split_discography(&page.albums);
        let releases = match (albums.len(), singles.len()) {
            (0, 0) => String::new(),
            (a, s) => format!("{} releases", a + s),
        };
        let genres = artist.meta.genres.join(", ");
        let meta = crate::app::state::join_meta_parts(&[&releases, &genres]);
        let bio = self.render_artist_bio(artist.meta.description.as_deref(), tokens, cx);
        let wave = self
            .state
            .sources
            .provider_with(&artist.id, capability::STATION)
            .map(|provider| {
                let (aid, name) = (artist.id.clone(), artist.title.clone());
                square_icon_button("rar-wave", Icon::Wave, false, tokens)
                    .tip("Start a wave from this artist", theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_start_station(
                            provider.clone(),
                            Some((aid.clone(), EntityKind::Artist)),
                            format!("Wave from {name}"),
                            cx,
                        );
                    }))
            });
        let like = self.remote_like_button("rar-like", artist, 36.0, tokens, cx);
        let has_top = !page.top_tracks.is_empty();

        let actions = div()
            .pt(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(has_top, |row| {
                row.child(
                    primary_icon_button("rar-play", Icon::Play, "Play", tokens).on_click(
                        cx.listener(|this, _, _, cx| {
                            let items = this.remote_list_items(RemoteList::ArtistTop);
                            this.action_play_remote_items(&items, 0, false, cx);
                        }),
                    ),
                )
                .child(
                    square_icon_button("rar-shuffle", Icon::Shuffle, false, tokens)
                        .tip("Shuffle top tracks", theme)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let items = this.remote_list_items(RemoteList::ArtistTop);
                            this.action_play_remote_items(&items, 0, true, cx);
                        })),
                )
            })
            .when_some(like, gpui::ParentElement::child)
            .when_some(wave, gpui::ParentElement::child);

        let head = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(22.0))
            .child(avatar)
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
                            .child_ellipsis(artist_display_name(&artist.title)),
                    )
                    .when(!meta.is_empty(), |c| {
                        c.child(
                            div()
                                .text_size(px(13.0))
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(meta),
                        )
                    })
                    .child(actions),
            );

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(head)
            .when_some(bio, gpui::ParentElement::child)
            .into_any_element()
    }

    fn render_similar_artists(
        &self,
        similar: &[ProviderItem],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap_x(px(18.0))
            .gap_y(px(18.0));
        for (idx, artist) in similar.iter().enumerate() {
            let target = self.state.sources.item_page(artist);
            row = row.child(
                div()
                    .id(("rar-sim", idx))
                    .w(px(104.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .when_some(target, |el, page| {
                        el.cursor_pointer()
                            .hover(|s| s.opacity(0.86))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_remote_page(page.clone(), Some(window), cx);
                            }))
                    })
                    .child(self.remote_avatar(artist, 88.0, tokens, cx))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(artist.title.clone()),
                    ),
            );
        }
        row.into_any_element()
    }

    pub(crate) fn remote_avatar(
        &self,
        artist: &ProviderItem,
        side: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_id = artist
            .art_id
            .as_deref()
            .and_then(|raw| ArtId::new(raw).ok());
        let art_size = if side > 72.0 {
            ArtSize::Thumb
        } else {
            ArtSize::Mini
        };
        let image = self.cover_image(art_id.as_ref(), art_size, cx);
        let base = div()
            .w(px(side))
            .h(px(side))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .relative()
            .bg(tokens.control_fill)
            .flex()
            .items_center()
            .justify_center();
        let filled = match image {
            Some(image) => base.child(
                img(image)
                    .w(px(side))
                    .h(px(side))
                    .rounded_full()
                    .object_fit(gpui::ObjectFit::Cover),
            ),
            None => base.child(icon(Icon::Artists, side * 0.36, tokens.ink_faint)),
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
}
