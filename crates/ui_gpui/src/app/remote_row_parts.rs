//! Pieces of the remote item row: linked artist and album credits, and the
//! kind chip that album, artist, and playlist results show in place of actions.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::remote_item_row::REMOTE_ROW_GROUP;
use crate::app::state::remote::EntityLink;
use crate::app::widgets::render_meta_chip;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, div, prelude::*};
use timbre_client_kernel::{AlbumId, ArtistId, EntityKind, ProviderItem};

impl TimbreApp {
    /// Artist names and album title, each opening its page when one exists.
    pub(crate) fn render_remote_subline(
        &self,
        item: &ProviderItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut parts: Vec<(String, Option<EntityLink>)> = item
            .artists
            .iter()
            .take(3)
            .map(|a| {
                let link = ArtistId::new(a.id.clone())
                    .ok()
                    .and_then(|id| self.state.sources.artist_link(&id))
                    .filter(|l| matches!(l, EntityLink::Remote(_)));
                (a.name.clone(), link)
            })
            .collect();
        if let Some(album) = item.album_name.as_deref().filter(|a| !a.trim().is_empty()) {
            let link = item
                .album_ref
                .as_deref()
                .and_then(|raw| AlbumId::new(raw).ok())
                .and_then(|id| self.state.sources.album_link(&id))
                .filter(|l| matches!(l, EntityLink::Remote(_)));
            parts.push((album.to_owned(), link));
        }
        if parts.is_empty() {
            return None;
        }
        let artist_count = item.artists.len().min(3);
        let mut line = div()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .overflow_hidden()
            .text_size(px(12.5))
            .text_color(tokens.ink_secondary);
        for (pos, (label, link)) in parts.into_iter().enumerate() {
            if pos > 0 {
                let sep = if pos == artist_count {
                    "  \u{00b7}  "
                } else {
                    ", "
                };
                line = line.child(div().flex_shrink_0().child(sep));
            }
            let mut el = div().id(("sub", pos)).min_w(px(0.0)).flex_shrink_1();
            if let Some(EntityLink::Remote(page)) = link {
                el = el
                    .cursor_pointer()
                    .hover(|s| s.text_color(tokens.ink_primary).underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_remote_page(page.clone(), Some(window), cx);
                    }));
            }
            line = line.child(el.child_ellipsis(label));
        }
        Some(line.into_any_element())
    }
}

pub(crate) fn render_kind_tail(
    kind: EntityKind,
    opens: bool,
    play_btn: Option<AnyElement>,
    tokens: &ThemeTokens,
) -> AnyElement {
    let label = match kind {
        EntityKind::Album => "Album",
        EntityKind::Artist => "Artist",
        EntityKind::Playlist => "Playlist",
        EntityKind::Track => "Track",
    };
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .when_some(play_btn, gpui::ParentElement::child)
        .child(render_meta_chip(label, false, tokens))
        .when(opens, |row| {
            row.child(
                div()
                    .opacity(0.45)
                    .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                    .child(icon(Icon::ArrowRight, 14.0, tokens.ink_secondary)),
            )
        })
        .into_any_element()
}
