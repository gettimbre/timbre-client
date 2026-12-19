//! `RemotePage::Collection`: paged provider playlist or generated mix page
//! with cover art, provider badge, Play, Shuffle, and Load more controls.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::remote_tracks::RemoteList;
use crate::app::source_chips::render_source_badge;
use crate::app::state::format_track_count;
use crate::app::state::remote::RemoteRef;
use crate::app::widgets::{empty_stage, primary_icon_button, secondary_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, uniform_list};
use timbre_client_kernel::{ArtId, PageQuery, ProviderItem};

const COLLECTION_PAGE_LIMIT: usize = 100;

impl TimbreApp {
    pub(crate) fn load_remote_collection(&mut self, r: RemoteRef, cx: &mut Context<Self>) {
        self.state.sources.remote.collection.request(r.clone());
        self.state.sources.remote.collection_cursor = None;
        self.state.sources.remote.collection_loading_more = false;
        self.fetch_collection_page(r, None, cx);
    }

    /// Append the next page of an open provider playlist or generated mix.
    pub(crate) fn action_more_collection(&mut self, cx: &mut Context<Self>) {
        let remote = &mut self.state.sources.remote;
        let (Some(r), Some(cursor)) = (
            remote.collection.id().cloned(),
            remote.collection_cursor.clone(),
        ) else {
            return;
        };
        if remote.collection_loading_more {
            return;
        }
        remote.collection_loading_more = true;
        cx.notify();
        self.fetch_collection_page(r, Some(cursor), cx);
    }

    /// Fetch the first page of a mix/playlist and immediately start playback.
    pub(crate) fn action_play_remote_collection(&mut self, r: RemoteRef, cx: &mut Context<Self>) {
        self.spawn_scoped(
            move |host| {
                let query = PageQuery {
                    limit: Some(COLLECTION_PAGE_LIMIT),
                    ..PageQuery::default()
                };
                host.provider_collection_items(&r.provider, &r.id, &query)
            },
            move |app, res, cx| match res {
                Ok(page) => {
                    if !page.items.is_empty() {
                        app.action_play_remote_items(&page.items, 0, false, cx);
                    }
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    /// Fetch a remote album's tracklist and immediately start playback.
    pub(crate) fn action_play_remote_album(&mut self, r: RemoteRef, cx: &mut Context<Self>) {
        self.spawn_scoped(
            move |host| host.provider_album(&r.provider, &r.id),
            move |app, res, cx| match res {
                Ok(page) => {
                    if !page.tracks.is_empty() {
                        app.action_play_remote_items(&page.tracks, 0, false, cx);
                    }
                }
                Err(err) => app.route_failure(&err, cx),
            },
            cx,
        );
    }

    fn fetch_collection_page(
        &mut self,
        r: RemoteRef,
        cursor: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let req = r.clone();
        let appending = cursor.is_some();
        self.spawn_scoped(
            move |host| {
                let query = PageQuery {
                    limit: Some(COLLECTION_PAGE_LIMIT),
                    cursor,
                    ..PageQuery::default()
                };
                host.provider_collection_items(&req.provider, &req.id, &query)
            },
            move |app, res, cx| {
                let remote = &mut app.state.sources.remote;
                if !remote.collection.is_current(&r) {
                    return;
                }
                remote.collection_loading_more = false;
                match res {
                    Ok(page) => {
                        remote.collection_cursor = page.next_cursor.filter(|_| page.has_more);
                        let mut items = if appending {
                            remote.collection.value().cloned().unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        app.remember_entities(
                            page.items.iter().map(ProviderItem::to_federated_entity),
                        );
                        items.extend(page.items);
                        app.state.sources.remote.collection.resolve(&r, items);
                    }
                    Err(err) => {
                        if !appending {
                            remote.collection.clear_if(&r);
                        }
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "collection page header, action buttons, track list, and load-more footer"
    )]
    pub(crate) fn render_remote_collection(
        &self,
        reference: &RemoteRef,
        title: &str,
        art_id: Option<&str>,
        items: &[ProviderItem],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parsed_art = art_id.and_then(|raw| ArtId::new(raw).ok());
        let cover = self.cover_image(parsed_art.as_ref(), ArtSize::Thumb, cx);
        let badge = self.provider_display_label(&reference.provider);
        let count = format_track_count(items.len());
        let has_more = self.state.sources.remote.collection_cursor.is_some();
        let loading_more = self.state.sources.remote.collection_loading_more;
        let can_play = !items.is_empty();

        let header = div()
            .w_full()
            .flex()
            .items_end()
            .gap(px(20.0))
            .pb(px(20.0))
            .child(render_cover_box(
                cover,
                reference.id.as_str(),
                title,
                144.0,
                10.0,
                false,
                self.state.theme,
                tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.ink_secondary)
                                    .child("Playlist"),
                            )
                            .child(render_source_badge(&badge, tokens)),
                    )
                    .child(
                        div()
                            .text_size(px(28.0))
                            .line_height(px(32.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(title.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(tokens.ink_faint)
                            .child(count),
                    )
                    .when(can_play, |col| {
                        col.child(
                            div()
                                .pt(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    primary_icon_button("rc-play", Icon::Play, "Play", tokens)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let list =
                                                this.remote_list_items(RemoteList::Collection);
                                            this.action_play_remote_items(&list, 0, false, cx);
                                        })),
                                )
                                .child(
                                    secondary_icon_button(
                                        "rc-shuffle",
                                        Icon::Shuffle,
                                        "Shuffle",
                                        false,
                                        tokens,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let list =
                                                this.remote_list_items(RemoteList::Collection);
                                            this.action_play_remote_items(&list, 0, true, cx);
                                        },
                                    )),
                                ),
                        )
                    }),
            );

        if items.is_empty() {
            return div()
                .w_full()
                .flex()
                .flex_col()
                .child(header)
                .child(empty_stage("This playlist has no tracks", tokens))
                .into_any_element();
        }

        let total = items.len();
        let tok = *tokens;
        let view_list = cx.entity().downgrade();
        let list = uniform_list("remote-collection-list", total, move |range, _, cx| {
            let Some(app_entity) = view_list.upgrade() else {
                return Vec::new();
            };
            app_entity.update(cx, |app, cx| {
                let Some(items) = app.state.sources.remote.collection.value() else {
                    return Vec::new();
                };
                let mut rows = Vec::with_capacity(range.len());
                for idx in range {
                    let Some(item) = items.get(idx) else {
                        continue;
                    };
                    rows.push(app.render_remote_track_row(
                        "rc-tr",
                        idx,
                        u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX),
                        item,
                        RemoteList::Collection,
                        true,
                        &tok,
                        cx,
                    ));
                }
                rows
            })
        })
        .size_full()
        .pb(px(if has_more { 8.0 } else { 28.0 }))
        .track_scroll(&self.remote_collection_scroll);

        let rows = smooth_scroll_list(
            &self.remote_collection_scroll,
            &self.smooth_scrolls.remote_collection,
            self.state.reduce_motion,
            list,
        );

        div()
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(header)
            .child(div().flex_1().min_h(px(0.0)).w_full().child(rows))
            .when(has_more, |col| {
                col.child(
                    div().pt(px(8.0)).pb(px(20.0)).child(
                        secondary_icon_button(
                            "rc-more",
                            Icon::Plus,
                            if loading_more {
                                "Loading..."
                            } else {
                                "Load more"
                            },
                            false,
                            tokens,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.action_more_collection(cx);
                        })),
                    ),
                )
            })
            .into_any_element()
    }
}
