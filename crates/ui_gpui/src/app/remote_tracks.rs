//! Shared pieces of the remote discovery pages: numbered provider track rows,
//! the capability-gated provider like button, and clickable artist credits.

use crate::app::TimbreApp;
use crate::app::album_tracks::{
    TRACK_ROW_GROUP, track_row_duration, track_row_leading, track_row_shell,
};
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::remote::EntityLink;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{borderless_icon_button, favorite_icon_button, render_meta_chip};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    ArtistId, Delivery, EntityKind, PlaybackState, ProviderArtist, ProviderItem,
};

/// Which loaded remote list a row plays from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoteList {
    Album,
    ArtistTop,
    Related,
    Collection,
}

impl TimbreApp {
    /// Snapshot of the items behind `list`, read at click time.
    pub(crate) fn remote_list_items(&self, list: RemoteList) -> Vec<ProviderItem> {
        let remote = &self.state.sources.remote;
        match list {
            RemoteList::Album => remote.album.value().map_or_default(|p| p.tracks.clone()),
            RemoteList::ArtistTop => remote
                .artist
                .value()
                .map_or_default(|p| p.top_tracks.clone()),
            RemoteList::Related => remote.related.value().cloned().unwrap_or_default(),
            RemoteList::Collection => remote.collection.value().cloned().unwrap_or_default(),
        }
    }

    /// Provider like heart, present only when the provider accepts library writes.
    pub(crate) fn remote_like_button(
        &self,
        id: impl Into<gpui::ElementId>,
        item: &ProviderItem,
        box_px: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        self.state
            .sources
            .provider_with(&item.id, capability::LIBRARY_WRITE)?;
        let likes = &self.state.sources.remote.likes;
        let is_on = likes.is_liked(&item.id, item.provider_liked);
        let pending = likes.is_pending(&item.id);
        let (item_id, kind, server) = (item.id.clone(), item.kind, item.provider_liked);
        let tip = match (is_on, kind) {
            (true, _) => "Remove from your provider likes",
            (false, EntityKind::Artist) => "Follow on your provider",
            (false, _) => "Like on your provider",
        };
        Some(
            favorite_icon_button(id, is_on, box_px * 0.5, box_px, tokens)
                .tip(tip, self.state.theme)
                .when(pending, |b| b.opacity(0.6))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.action_toggle_provider_like(item_id.clone(), kind, server, cx);
                })),
        )
    }

    /// Numbered `44px` provider track row playing `list` from `idx` on click.
    #[expect(
        clippy::too_many_arguments,
        reason = "row takes its id prefix, list position, display number, item, source list, and credit visibility"
    )]
    pub(crate) fn render_remote_track_row(
        &self,
        id_prefix: &'static str,
        idx: usize,
        num: u32,
        item: &ProviderItem,
        list: RemoteList,
        show_artists: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_active = self
            .playback
            .active_track()
            .is_some_and(|t| t.id.as_str() == item.id);
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let is_drm = item.delivery == Delivery::ClientDrm;
        let queue_item = item.clone();
        let like = self
            .remote_like_button((id_prefix, idx * 2 + 1), item, 26.0, tokens, cx)
            .map(|b| {
                if self
                    .state
                    .sources
                    .remote
                    .likes
                    .is_liked(&item.id, item.provider_liked)
                {
                    b.into_any_element()
                } else {
                    b.opacity(0.0)
                        .group_hover(TRACK_ROW_GROUP, |s| s.opacity(1.0))
                        .into_any_element()
                }
            });
        let credits = show_artists
            .then(|| join_artist_names(&item.artists))
            .filter(|s| !s.is_empty());

        let title_col = remote_title_col(item, is_active, is_drm, like, credits, tokens);

        track_row_shell((id_prefix, idx * 2), is_active, tokens)
            .when(show_artists, |r| r.h(px(52.0)))
            .when(is_drm, |r| r.opacity(0.55))
            .on_click(cx.listener(move |this, _, _, cx| {
                let items = this.remote_list_items(list);
                this.action_play_remote_items(&items, idx, false, cx);
            }))
            .child(track_row_leading(is_active, playing, num, tokens))
            .child(title_col)
            .child(
                borderless_icon_button(
                    (id_prefix, idx * 2 + 2),
                    Icon::Plus,
                    14.0,
                    28.0,
                    false,
                    tokens,
                )
                .tip("Add to queue", self.state.theme)
                .opacity(0.0)
                .group_hover(TRACK_ROW_GROUP, |s| s.opacity(1.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.action_queue_remote_items(std::slice::from_ref(&queue_item), cx);
                })),
            )
            .child(track_row_duration(
                item.duration_ms.unwrap_or(0),
                13.0,
                tokens,
            ))
            .into_any_element()
    }

    /// Artist credits where each name opens its page when the provider serves one.
    pub(crate) fn render_artist_credits(
        &self,
        id_prefix: &'static str,
        artists: &[ProviderArtist],
        text_px: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .items_center()
            .text_size(px(text_px))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tokens.ink_primary);
        for (idx, artist) in artists.iter().enumerate() {
            if idx > 0 {
                row = row.child(div().text_color(tokens.ink_secondary).child(", "));
            }
            let name: SharedString = artist.name.clone().into();
            let link = ArtistId::new(artist.id.clone()).ok().filter(|id| {
                matches!(
                    self.state.sources.artist_link(id),
                    Some(EntityLink::Remote(_))
                )
            });
            let mut el = div().id((id_prefix, idx)).child(name);
            if let Some(ar_id) = link {
                el = el
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.82).underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_artist_link(&ar_id, Some(window), cx);
                    }));
            }
            row = row.child(el);
        }
        row.into_any_element()
    }
}

/// Comma-joined credited artist names.
pub(crate) fn join_artist_names(artists: &[ProviderArtist]) -> String {
    artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn remote_title_col(
    item: &ProviderItem,
    is_active: bool,
    is_drm: bool,
    like: Option<AnyElement>,
    credits: Option<String>,
    tokens: &ThemeTokens,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_shrink_1()
                        .text_size(px(14.0))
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
                        .child_ellipsis(item.title.clone()),
                )
                .when(item.explicit == Some(true), |r| {
                    r.child(render_meta_chip("E", false, tokens))
                })
                .when(item.meta.is_preview(), |r| {
                    r.child(render_meta_chip("Preview", false, tokens))
                })
                .when(is_drm, |r| r.child(render_meta_chip("DRM", true, tokens)))
                .when_some(like, gpui::ParentElement::child),
        )
        .when_some(credits, |col, names| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(names),
            )
        })
}
