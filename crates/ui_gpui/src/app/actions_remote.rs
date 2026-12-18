//! Remote discovery navigation: album/artist credit links that branch between
//! local and provider pages, stale-safe loads of provider album, artist, and
//! related pages, and playing or queueing provider items.

use crate::app::TimbreApp;
use crate::app::motion::{LOADING_HINT_DELAY, SEARCH_BODY_OMEGA};
use crate::app::state::Route;
use crate::app::state::remote::{DiscographyTab, EntityLink, RemotePage, RemoteRef};
use crate::scale::px;
use gpui::{Context, ScrollStrategy, Window, point};
use std::collections::HashSet;
use std::sync::Arc;
use timbre_client_kernel::{
    AlbumId, ArtistId, FederatedEntity, PageQuery, ProviderItem, Track, TrackId,
};

const RELATED_PAGE: usize = 30;

impl TimbreApp {
    /// Open an album credit: local Album Detail, a provider album page, or nothing.
    pub(crate) fn open_album_link(
        &mut self,
        album_id: &AlbumId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match self.state.sources.album_link(album_id) {
            Some(EntityLink::LocalAlbum(id)) => self.open_album(id, window, cx),
            Some(EntityLink::Remote(page)) => self.open_remote_page(page, window, cx),
            Some(EntityLink::LocalArtist(_)) | None => {}
        }
    }

    /// Open an artist credit: local Artists detail or a provider artist page.
    pub(crate) fn open_artist_link(
        &mut self,
        artist_id: &ArtistId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match self.state.sources.artist_link(artist_id) {
            Some(EntityLink::LocalArtist(id)) => {
                self.navigate(Route::Artists, window, cx);
                self.action_select_artist(id, cx);
            }
            Some(EntityLink::Remote(page)) => self.open_remote_page(page, window, cx),
            Some(EntityLink::LocalAlbum(_)) | None => {}
        }
    }

    /// Navigate to a provider page; the load starts from `navigate`.
    pub(crate) fn open_remote_page(
        &mut self,
        page: RemotePage,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.state.connection.offline_mode {
            return;
        }
        self.navigate(Route::Remote(page), window, cx);
    }

    /// Request the data of `page` unless it is already loaded or loading.
    pub(crate) fn ensure_remote_page(&mut self, page: &RemotePage, cx: &mut Context<Self>) {
        let remote = &self.state.sources.remote;
        let current = match page {
            RemotePage::Album(r) => remote.album.is_current(r),
            RemotePage::Artist(r) => remote.artist.is_current(r),
            RemotePage::Related { seed, .. } => remote.related.is_current(seed),
            RemotePage::Collection { reference, .. } => remote.collection.is_current(reference),
        };
        if current {
            return;
        }
        self.remote_scroll.set_offset(point(px(0.0), px(0.0)));
        self.remote_collection_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        match page.clone() {
            RemotePage::Album(r) => self.load_remote_album(r, cx),
            RemotePage::Artist(r) => self.load_remote_artist(r, cx),
            RemotePage::Related { seed, .. } => self.load_related(seed, cx),
            RemotePage::Collection { reference, .. } => self.load_remote_collection(reference, cx),
        }
    }

    fn wake_for_loading_hint(&self, cx: &mut Context<Self>) {
        let epoch = self.state.session_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_HINT_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch == epoch && app.state.route.remote_page().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_remote_album(&mut self, r: RemoteRef, cx: &mut Context<Self>) {
        self.state.sources.remote.album.request(r.clone());
        self.wake_for_loading_hint(cx);
        let req = r.clone();
        self.spawn_scoped(
            move |host| host.provider_album(&req.provider, &req.id),
            move |app, res, cx| {
                match res {
                    Ok(page) => {
                        app.remember_entities(
                            page.tracks.iter().map(ProviderItem::to_federated_entity),
                        );
                        app.state.sources.remote.album.resolve(&r, page);
                    }
                    Err(err) => {
                        if !app.state.sources.remote.album.is_current(&r) {
                            return;
                        }
                        app.state.sources.remote.album.clear_if(&r);
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn load_remote_artist(&mut self, r: RemoteRef, cx: &mut Context<Self>) {
        let remote = &mut self.state.sources.remote;
        remote.artist.request(r.clone());
        remote.discography = DiscographyTab::Albums;
        remote.discography_motion.clear();
        remote.bio_expanded = false;
        self.wake_for_loading_hint(cx);
        let req = r.clone();
        self.spawn_scoped(
            move |host| host.provider_artist(&req.provider, &req.id),
            move |app, res, cx| {
                match res {
                    Ok(page) => {
                        app.state.sources.remote.artist.resolve(&r, page);
                    }
                    Err(err) => {
                        if !app.state.sources.remote.artist.is_current(&r) {
                            return;
                        }
                        app.state.sources.remote.artist.clear_if(&r);
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn load_related(&mut self, seed: RemoteRef, cx: &mut Context<Self>) {
        self.state.sources.remote.related.request(seed.clone());
        self.state.sources.remote.related_cursor = None;
        self.state.sources.remote.related_loading_more = false;
        self.wake_for_loading_hint(cx);
        self.fetch_related_page(seed, None, cx);
    }

    /// Append the next related page.
    pub(crate) fn action_more_related(&mut self, cx: &mut Context<Self>) {
        let remote = &mut self.state.sources.remote;
        let (Some(seed), Some(cursor)) =
            (remote.related.id().cloned(), remote.related_cursor.clone())
        else {
            return;
        };
        if remote.related_loading_more {
            return;
        }
        remote.related_loading_more = true;
        cx.notify();
        self.fetch_related_page(seed, Some(cursor), cx);
    }

    fn fetch_related_page(
        &mut self,
        seed: RemoteRef,
        cursor: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let req = seed.clone();
        let appending = cursor.is_some();
        self.spawn_scoped(
            move |host| {
                let query = PageQuery {
                    limit: Some(RELATED_PAGE),
                    cursor,
                    ..PageQuery::default()
                };
                host.provider_related(&req.provider, &req.id, &query)
            },
            move |app, res, cx| {
                let remote = &mut app.state.sources.remote;
                if !remote.related.is_current(&seed) {
                    return;
                }
                remote.related_loading_more = false;
                match res {
                    Ok(page) => {
                        remote.related_cursor = page.next_cursor.filter(|_| page.has_more);
                        let mut items = if appending {
                            remote.related.value().cloned().unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        items.extend(page.items);
                        remote.related.resolve(&seed, items);
                    }
                    Err(err) => {
                        if !appending {
                            remote.related.clear_if(&seed);
                        }
                        app.route_failure(&err, cx);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Switch the visible discography half with a short directional slide.
    pub(crate) fn action_set_discography(&mut self, tab: DiscographyTab, cx: &mut Context<Self>) {
        let remote = &mut self.state.sources.remote;
        if remote.discography == tab {
            return;
        }
        let dy = if tab == DiscographyTab::Singles {
            8.0
        } else {
            -8.0
        };
        remote.discography = tab;
        remote
            .discography_motion
            .trigger(dy, 0.26, SEARCH_BODY_OMEGA, self.state.reduce_motion);
        cx.notify();
    }

    /// Remember track snapshots without losing those of the play queue.
    pub(crate) fn remember_entities(
        &mut self,
        entities: impl IntoIterator<Item = FederatedEntity>,
    ) {
        let pinned = self.queued_entity_ids();
        for entity in entities {
            self.state.sources.upsert_entity_keeping(entity, &pinned);
        }
    }

    /// Wire ids of the remote tracks in the play queue and of the active track.
    pub(crate) fn queued_entity_ids(&self) -> HashSet<String> {
        let active = self.playback.active_track().map(|t| t.id.clone());
        self.playback
            .queue()
            .visible_tracks()
            .into_iter()
            .chain(active)
            .filter(TrackId::is_remote)
            .map(|id| id.as_str().to_owned())
            .collect()
    }

    /// Convert provider track items into queue tracks and remember their snapshots.
    pub(crate) fn adopt_remote_tracks(
        &mut self,
        items: &[ProviderItem],
        cx: &mut Context<Self>,
    ) -> Vec<Track> {
        let mut tracks = Vec::with_capacity(items.len());
        let mut kept = Vec::with_capacity(items.len());
        for item in items {
            if item.kind != timbre_client_kernel::EntityKind::Track {
                continue;
            }
            if let Some(track) = item.to_track() {
                tracks.push(track);
                kept.push(item.clone());
            }
        }
        self.remember_entities(kept.iter().map(ProviderItem::to_federated_entity));
        let host = Arc::clone(&self.host);
        cx.background_executor()
            .spawn(async move {
                for item in &kept {
                    let _ = host.remember_provider_item(item);
                }
            })
            .detach();
        tracks
    }

    /// Play provider track items starting at `start` (an index into `items`).
    pub(crate) fn action_play_remote_items(
        &mut self,
        items: &[ProviderItem],
        start: usize,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) {
        let start_id = items.get(start).map(|i| i.id.clone());
        let tracks = self.adopt_remote_tracks(items, cx);
        let start_idx = start_id
            .and_then(|id| tracks.iter().position(|t| t.id.as_str() == id))
            .unwrap_or(0);
        self.action_play_tracks(tracks, start_idx, shuffle, cx);
    }

    /// Append provider track items to the end of the queue.
    pub(crate) fn action_queue_remote_items(
        &mut self,
        items: &[ProviderItem],
        cx: &mut Context<Self>,
    ) {
        for track in self.adopt_remote_tracks(items, cx) {
            self.action_add_to_queue(track, cx);
        }
    }
}
