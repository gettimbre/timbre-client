//! Remote collections panel inside `Route::Sources`: the collection list and
//! one open collection's tracks, with removal from writable provider playlists.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::sources_link::{muted_hint, render_collection_row};
use crate::app::widgets::{borderless_icon_button, section_heading};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::EntityKind;
use timbre_client_kernel::model_federation::capability;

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
                ),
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
