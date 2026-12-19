//! Remote collections panel inside `Route::Sources`: the collection list,
//! hover Play actions, and one open collection's tracks with Play/Shuffle and
//! removal from writable provider playlists.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::sources_link::muted_hint;
use crate::app::state::remote::RemoteRef;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{
    borderless_icon_button, primary_icon_button, secondary_icon_button, section_heading,
};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{ArtId, EntityKind, ProviderItem};

const COLLECTION_ROW_GROUP: &str = "src-col-row-grp";

impl TimbreApp {
    fn open_collection_is_writable_playlist(&self, provider_id: &str) -> bool {
        let sources = &self.state.sources;
        sources.supports(provider_id, capability::LIBRARY_WRITE)
            && sources.selected_collection.as_ref().is_some_and(|(id, _)| {
                sources
                    .collections
                    .iter()
                    .any(|c| c.id == *id && c.kind == EntityKind::Playlist)
            })
    }

    pub(crate) fn render_collection_detail(
        &self,
        provider_id: &str,
        display_name: &str,
        title: &str,
        show_loading_hint: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pid_back = provider_id.to_owned();
        let can_play = !self.state.sources.loading_collections
            && !self.state.sources.collection_items.is_empty();
        let mut section = div().w_full().flex().flex_col().gap(px(12.0)).child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    borderless_icon_button(
                        "src-col-back",
                        Icon::ChevronLeft,
                        15.0,
                        30.0,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_browse_provider_collections(pid_back.clone(), cx);
                    })),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_faint)
                        .child(display_name.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_faint)
                        .child("/"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(title.to_owned()),
                )
                .when(can_play, |row| {
                    row.child(
                        primary_icon_button("src-col-play", Icon::Play, "Play", tokens).on_click(
                            cx.listener(|this, _, _, cx| {
                                let items = this.state.sources.collection_items.clone();
                                this.action_play_remote_items(&items, 0, false, cx);
                            }),
                        ),
                    )
                    .child(
                        secondary_icon_button(
                            "src-col-shuffle",
                            Icon::Shuffle,
                            "Shuffle",
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let items = this.state.sources.collection_items.clone();
                            this.action_play_remote_items(&items, 0, true, cx);
                        })),
                    )
                }),
        );
        if self.state.sources.loading_collections {
            if show_loading_hint {
                section = section.child(muted_hint("Loading tracks...", tokens));
            }
        } else if self.state.sources.collection_items.is_empty() {
            section = section.child(muted_hint("This collection has no tracks.", tokens));
        } else {
            let removable = self.open_collection_is_writable_playlist(provider_id);
            let mut rows = div().w_full().flex().flex_col().gap(px(2.0));
            for (idx, item) in self.state.sources.collection_items.iter().enumerate() {
                rows = rows.child(self.render_remote_item_row(
                    "src-col-item",
                    idx,
                    item,
                    removable,
                    tokens,
                    cx,
                ));
            }
            section = section.child(rows);
        }
        section.into_any_element()
    }

    pub(crate) fn render_collection_list(
        &self,
        provider_id: &str,
        show_loading_hint: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut section = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_heading("Collections", tokens));
        if self.state.sources.loading_collections {
            if show_loading_hint {
                section = section.child(muted_hint("Loading collections...", tokens));
            }
        } else if self.state.sources.collections.is_empty() {
            section = section.child(muted_hint(
                "No collections returned by this source.",
                tokens,
            ));
        } else {
            let mut list = div().w_full().flex().flex_col().gap(px(4.0));
            for (idx, col_item) in self.state.sources.collections.iter().enumerate() {
                list = list.child(render_collection_row(
                    self,
                    idx,
                    provider_id,
                    col_item,
                    tokens,
                    cx,
                ));
            }
            section = section.child(list);
        }
        section.into_any_element()
    }
}

pub(crate) fn render_collection_row(
    app: &TimbreApp,
    idx: usize,
    provider_id: &str,
    item: &ProviderItem,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let pid = provider_id.to_owned();
    let cid = item
        .id
        .split_once('~')
        .map_or_else(|| item.id.clone(), |(_, native)| native.to_owned());
    let title = item.title.clone();
    let play_ref = (item.kind == EntityKind::Playlist).then(|| {
        RemoteRef::parse(&item.id).unwrap_or_else(|| RemoteRef {
            provider: provider_id.to_owned(),
            id: item.id.clone(),
        })
    });
    let thumb = collection_thumb(app, item, tokens, cx);

    let play_btn = play_ref.map(|reference| {
        borderless_icon_button(
            ("src-col-play-row", idx),
            Icon::Play,
            13.0,
            28.0,
            false,
            tokens,
        )
        .tip("Play", app.state.theme)
        .opacity(0.0)
        .group_hover(COLLECTION_ROW_GROUP, |s| s.opacity(1.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.action_play_remote_collection(reference.clone(), cx);
        }))
    });

    div()
        .id(("src-col", idx))
        .group(COLLECTION_ROW_GROUP)
        .w_full()
        .h(px(48.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .active(|s| s.bg(tokens.active_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_open_provider_collection(pid.clone(), cid.clone(), title.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(thumb)
                .child(
                    div()
                        .min_w(px(0.0))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(item.title.clone()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .children(play_btn)
                .child(
                    div()
                        .opacity(0.45)
                        .group_hover(COLLECTION_ROW_GROUP, |s| s.opacity(1.0))
                        .child(icon(Icon::ArrowRight, 14.0, tokens.ink_secondary)),
                ),
        )
        .into_any_element()
}

fn collection_thumb(
    app: &TimbreApp,
    item: &ProviderItem,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let art_id = item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
    let art = app.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
    if art.is_some() {
        render_cover_box(
            art,
            &item.id,
            &item.title,
            34.0,
            5.0,
            false,
            app.state.theme,
            tokens,
        )
        .into_any_element()
    } else {
        div()
            .w(px(34.0))
            .h(px(34.0))
            .flex_shrink_0()
            .rounded(px(5.0))
            .bg(tokens.control_fill)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Playlists, 15.0, tokens.ink_secondary))
            .into_any_element()
    }
}
