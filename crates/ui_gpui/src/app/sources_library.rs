//! Typed provider library inside `Route::Sources`: the concentric segmented
//! tab switcher and the four tab bodies (playlists, liked tracks, saved
//! albums, followed artists) with "Load more" paging.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::search_remote::scope_segment;
use crate::app::sources_collections::render_collection_row;
use crate::app::sources_link::muted_hint;
use crate::app::state::sources_library::LibraryTab;
use crate::app::widgets::{primary_icon_button, secondary_button, secondary_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, Div, FontWeight, div, prelude::*};
use timbre_client_kernel::{ArtId, ProviderItem};

const ALBUM_CARD_PX: f32 = 148.0;
const ARTIST_AVATAR_PX: f32 = 88.0;

impl TimbreApp {
    /// Segmented Playlists / Liked Tracks / Saved Albums / Followed Artists switcher.
    pub(crate) fn render_library_tabs(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sources = &self.state.sources;
        let mut group = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .border_1()
            .border_color(tokens.surface_line);
        for tab in LibraryTab::ALL {
            let active = sources.library_tab == tab && sources.selected_collection.is_none();
            group = group.child(
                scope_segment(
                    ("src-lib-tab", tab.index()),
                    tab.label(),
                    active,
                    None,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_library_tab(tab, cx);
                })),
            );
        }
        div()
            .w_full()
            .flex()
            .items_center()
            .child(group)
            .into_any_element()
    }

    /// Body of the visible library tab.
    pub(crate) fn render_library_body(
        &self,
        provider_id: &str,
        show_loading_hint: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sources = &self.state.sources;
        let tab = sources.library_tab;
        let section = div().w_full().flex().flex_col().gap(px(12.0));
        if sources.loading_collections {
            let hint = show_loading_hint.then(|| muted_hint("Loading library...", tokens));
            return section.children(hint).into_any_element();
        }
        if sources.collections.is_empty() {
            return section
                .child(muted_hint(empty_label(tab), tokens))
                .into_any_element();
        }
        let body = match tab {
            LibraryTab::Playlists => {
                let mut list = div().w_full().flex().flex_col().gap(px(4.0));
                for (idx, item) in sources.collections.iter().enumerate() {
                    list = list.child(render_collection_row(
                        self,
                        idx,
                        provider_id,
                        item,
                        tokens,
                        cx,
                    ));
                }
                list.into_any_element()
            }
            LibraryTab::LikedTracks => self.render_liked_tracks(tokens, cx),
            LibraryTab::SavedAlbums => {
                let mut grid = library_grid();
                for (idx, item) in sources.collections.iter().enumerate() {
                    grid = grid.child(self.render_library_album(idx, item, tokens, cx));
                }
                grid.into_any_element()
            }
            LibraryTab::FollowedArtists => {
                let mut grid = library_grid();
                for (idx, item) in sources.collections.iter().enumerate() {
                    grid = grid.child(self.render_library_artist(idx, item, tokens, cx));
                }
                grid.into_any_element()
            }
        };
        let more = sources.library_paging.has_more.then(|| {
            let busy = sources.library_paging.loading_more;
            let label = if busy { "Loading..." } else { "Load more" };
            div().w_full().flex().justify_center().child(
                secondary_button("src-lib-more", label, busy, tokens).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.action_load_more_collections(cx);
                    },
                )),
            )
        });
        section.child(body).children(more).into_any_element()
    }

    fn render_liked_tracks(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                primary_icon_button("src-liked-play", Icon::Play, "Play All", tokens).on_click(
                    cx.listener(|this, _, _, cx| this.action_play_library_tracks(false, cx)),
                ),
            )
            .child(
                secondary_icon_button("src-liked-shuffle", Icon::Shuffle, "Shuffle", false, tokens)
                    .on_click(
                        cx.listener(|this, _, _, cx| this.action_play_library_tracks(true, cx)),
                    ),
            );
        let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
        for (idx, item) in self.state.sources.collections.iter().enumerate() {
            rows =
                rows.child(self.render_remote_item_row("src-liked", idx, item, false, tokens, cx));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(actions)
            .child(rows)
            .into_any_element()
    }

    fn render_library_album(
        &self,
        idx: usize,
        item: &ProviderItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_id = item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Thumb, cx);
        let artists = item
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let open = item.clone();
        div()
            .id(("src-lib-album", idx))
            .w(px(ALBUM_CARD_PX))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(|s| s.opacity(0.86))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action_open_library_item(open.clone(), window, cx);
            }))
            .child(render_cover_box(
                art,
                &item.id,
                &item.title,
                ALBUM_CARD_PX,
                8.0,
                false,
                self.state.theme,
                tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(artists),
                    ),
            )
            .into_any_element()
    }

    fn render_library_artist(
        &self,
        idx: usize,
        item: &ProviderItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let opens = self.state.sources.library_open(item).is_some();
        let open = item.clone();
        div()
            .id(("src-lib-artist", idx))
            .w(px(104.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .when(opens, |el| {
                el.cursor_pointer()
                    .hover(|s| s.opacity(0.86))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_open_library_item(open.clone(), window, cx);
                    }))
            })
            .child(self.remote_avatar(item, ARTIST_AVATAR_PX, tokens, cx))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_primary)
                    .child_ellipsis(item.title.clone()),
            )
            .into_any_element()
    }
}

fn library_grid() -> Div {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap_x(px(18.0))
        .gap_y(px(18.0))
}

const fn empty_label(tab: LibraryTab) -> &'static str {
    match tab {
        LibraryTab::Playlists => "No playlists in this library.",
        LibraryTab::LikedTracks => "No liked tracks yet.",
        LibraryTab::SavedAlbums => "No saved albums yet.",
        LibraryTab::FollowedArtists => "No followed artists yet.",
    }
}
