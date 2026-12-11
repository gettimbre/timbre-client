//! Typed provider library actions inside `Route::Sources`: tab switching,
//! "Load more" paging, playing liked tracks, and opening library items.

use crate::app::TimbreApp;
use crate::app::motion::STAGE_TAB_OMEGA;
use crate::app::state::sources_library::{LIBRARY_PAGE, LibraryOpen, LibraryTab};
use gpui::{Context, Window};
use std::time::Instant;
use timbre_client_kernel::{PageQuery, ProviderItem};

impl TimbreApp {
    /// First page request: typed libraries page by [`LIBRARY_PAGE`], plain
    /// collections keep the server default.
    pub(crate) fn first_collections_page(&self) -> PageQuery {
        if self.state.sources.active_collection_kind().is_some() {
            PageQuery {
                offset: Some(0),
                limit: Some(LIBRARY_PAGE),
                cursor: None,
            }
        } else {
            PageQuery::default()
        }
    }

    /// Fetch one collections page of the selected provider for request `seq`.
    pub(crate) fn fetch_collections_page(
        &mut self,
        provider_id: String,
        seq: u64,
        page: PageQuery,
        append: bool,
        cx: &mut Context<Self>,
    ) {
        let kind = self.state.sources.active_collection_kind();
        self.spawn_scoped(
            move |host| match kind {
                Some(kind) => host.provider_collections_of(&provider_id, kind, &page),
                None => host.provider_collections(&provider_id, &page),
            },
            move |app, res, cx| {
                match res {
                    Ok(page) => {
                        if !app.state.sources.apply_collections_page(seq, page, append) {
                            return;
                        }
                    }
                    Err(err) => {
                        if !app.state.sources.fail_collections_load(seq) {
                            return;
                        }
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Switch the typed library tab with a slide in the direction of travel.
    pub(crate) fn action_set_library_tab(&mut self, tab: LibraryTab, cx: &mut Context<Self>) {
        let Some(provider_id) = self.state.sources.selected_provider.clone() else {
            return;
        };
        let Some(dy) = self.state.sources.switch_library_tab(tab) else {
            return;
        };
        self.state.sources.playlist_picker_item = None;
        self.state.sources.picker_motion.clear();
        let seq = self.state.sources.begin_collections_load(Instant::now());
        let reduce = self.state.reduce_motion;
        self.state
            .sources
            .collections_motion
            .trigger(dy, 0.26, STAGE_TAB_OMEGA, reduce);
        self.schedule_sources_loading_hint(seq, cx);
        cx.notify();
        let first = self.first_collections_page();
        self.fetch_collections_page(provider_id, seq, first, false, cx);
    }

    /// Append the next page of the visible library tab.
    pub(crate) fn action_load_more_collections(&mut self, cx: &mut Context<Self>) {
        let Some(provider_id) = self.state.sources.selected_provider.clone() else {
            return;
        };
        let Some((seq, page)) = self.state.sources.begin_load_more() else {
            return;
        };
        cx.notify();
        self.fetch_collections_page(provider_id, seq, page, true, cx);
    }

    /// Play every loaded liked track, optionally shuffled.
    pub(crate) fn action_play_library_tracks(&mut self, shuffle: bool, cx: &mut Context<Self>) {
        let items = self.state.sources.collections.clone();
        self.action_play_remote_items(&items, 0, shuffle, cx);
    }

    /// Open a library item: a playlist's tracks, an album or artist page, or play a track.
    pub(crate) fn action_open_library_item(
        &mut self,
        item: ProviderItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(provider_id) = self.state.sources.selected_provider.clone() else {
            return;
        };
        match self.state.sources.library_open(&item) {
            Some(LibraryOpen::Collection {
                collection_id,
                title,
            }) => self.action_open_provider_collection(provider_id, collection_id, title, cx),
            Some(LibraryOpen::Page(page)) => self.open_remote_page(page, Some(window), cx),
            Some(LibraryOpen::Play) => self.action_play_provider_item(item, cx),
            None => {}
        }
    }
}
