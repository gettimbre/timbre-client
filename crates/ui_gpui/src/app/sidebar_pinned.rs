//! Sidebar `Pinned` quick-access strip: favorites first, else recently played
//! albums, else omitted cleanly.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_track_count;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::Album;

impl TimbreApp {
    pub(crate) fn render_sidebar_pinned(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (heading, source): (&str, &[Album]) = if self.state.catalog.favorite_albums.is_empty() {
            ("Recent", &self.state.catalog.recent_albums)
        } else {
            ("Pinned", &self.state.catalog.favorite_albums)
        };

        let mut section = div()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .pt(px(18.0))
            .px(px(14.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        if source.is_empty() {
            return section.into_any_element();
        }
        section = section.child(
            div()
                .px(px(10.0))
                .pb(px(5.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_secondary)
                .child(heading),
        );
        for (idx, album) in source.iter().take(4).enumerate() {
            section = section.child(self.render_pinned_album_row(idx, album, tokens, cx));
        }
        section.into_any_element()
    }

    fn render_pinned_album_row(
        &self,
        idx: usize,
        album: &Album,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let active = self.state.route.detail_album() == Some(&album.id);
        let art = self.cover_image(album.cover_art_id.as_ref(), ArtSize::Mini, cx);
        let aid = album.id.clone();
        let sub = if album.display_artist.trim().is_empty() {
            format_track_count(usize::try_from(album.song_count).unwrap_or(0))
        } else {
            album.display_artist.clone()
        };

        div()
            .id(("side-pin", idx))
            .w_full()
            .h(px(46.0))
            .px(px(8.0))
            .rounded(px(8.0))
            .bg(if active {
                tokens.active_fill
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(tokens.hover_fill))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_album(aid.clone(), Some(window), cx);
            }))
            .child(render_cover_box(
                art,
                album.id.as_str(),
                &album.name,
                36.0,
                5.0,
                false,
                theme,
                tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(album.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(sub),
                    ),
            )
            .into_any_element()
    }
}
