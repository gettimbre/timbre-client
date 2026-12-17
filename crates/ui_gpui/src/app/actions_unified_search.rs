//! Debounced unified search dispatch, best-quality playback launch with ordered
//! fallback chain, source switching, and optimistic mutations for
//! `UnifiedSearchItem` rows.

use crate::app::TimbreApp;
use crate::app::motion::LOADING_HINT_DELAY;
use crate::app::state::SearchScope;
use gpui::Context;
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{RecoveryKind, TrackId, UnifiedSearchItem};

const UNIFIED_SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
const UNIFIED_SEARCH_LIMIT: usize = 40;

impl TimbreApp {
    /// Debounce unified federated search by 250 ms using latest-wins sequencing
    /// without resetting scroll position when provider results merge in.
    pub(crate) fn schedule_unified_search(&mut self, cx: &mut Context<Self>) {
        if self.state.sources.search_scope != SearchScope::All
            || self.state.connection.offline_mode
            || !self.state.sources.has_searchable_providers()
        {
            self.state.sources.unified.clear();
            return;
        }
        let query = self.state.search_query.trim().to_owned();
        self.state.sources.playlist_picker_item = None;
        if query.is_empty() {
            self.state.sources.unified.clear();
            return;
        }
        let req_seq = self
            .state
            .sources
            .unified
            .begin_request(query.clone(), Instant::now());
        let epoch = self.state.session_epoch;

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_HINT_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch == epoch
                    && app.state.sources.unified.seq == req_seq
                    && app.state.sources.unified.loading
                {
                    cx.notify();
                }
            });
        })
        .detach();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(UNIFIED_SEARCH_DEBOUNCE)
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch || app.state.sources.unified.seq != req_seq {
                    return;
                }
                let q = query.clone();
                app.spawn_scoped(
                    move |host| host.unified_search(&q, Some("all"), UNIFIED_SEARCH_LIMIT),
                    move |app, res, cx| {
                        match res {
                            Ok(resp) => {
                                if app.state.sources.unified.apply_response(req_seq, resp) {
                                    // Never reset scroll or trigger a jerky jump: local hits
                                    // are already visible and upgrade smoothly in place.
                                    cx.notify();
                                }
                            }
                            Err(err) => {
                                // Older servers without `/api/v1/search/unified` degrade quietly
                                // to instant local search without flashing an error banner.
                                let banner = if matches!(
                                    err.recovery,
                                    RecoveryKind::NotFound | RecoveryKind::Internal
                                ) {
                                    None
                                } else {
                                    Some(err.public_message.clone())
                                };
                                if app.state.sources.unified.apply_error(req_seq, banner) {
                                    cx.notify();
                                }
                            }
                        }
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Play a deduplicated search item immediately using its best playable
    /// source (or an explicit `chosen_source_id`), arming the remaining playable
    /// alternatives as an ordered fallback chain.
    pub(crate) fn action_play_unified_item(
        &mut self,
        item: &UnifiedSearchItem,
        chosen_source_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let chosen_src = chosen_source_id
            .and_then(|sid| item.sources.iter().find(|s| s.id == sid && s.playable))
            .or_else(|| item.sources.iter().find(|s| s.playable));

        let Some(track) = (if let Some(src) = chosen_src {
            if src.in_library
                && let Ok(tid) = TrackId::new(&src.id)
                && let Some(local) = self.state.catalog.track_by_id(&tid).cloned()
            {
                Some(local)
            } else {
                item.source_to_track(src)
            }
        } else if item.playable {
            item.to_track()
        } else {
            None
        }) else {
            return;
        };

        let chosen_id = track.id.as_str().to_owned();
        let alternatives = item.playable_alternatives(&chosen_id);
        self.state
            .sources
            .unified
            .set_playback_fallbacks(track.id.clone(), alternatives);
        self.state.sources.unified.expanded_source_picker = None;

        if track.id.is_remote() {
            let mut entity = item.to_federated_entity();
            entity.id.clone_from(&chosen_id);
            self.state.sources.upsert_entity(entity);
            let mut provider_item = item.to_provider_item();
            provider_item.id = chosen_id;
            let host = Arc::clone(&self.host);
            cx.background_executor()
                .spawn(async move {
                    let _ = host.remember_provider_item(&provider_item);
                })
                .detach();
        }
        self.action_play_tracks(vec![track], 0, false, cx);
    }

    /// Append the best playable source of a unified item to the queue.
    pub(crate) fn action_queue_unified_item(
        &mut self,
        item: &UnifiedSearchItem,
        cx: &mut Context<Self>,
    ) {
        if item.in_library
            && let Some(lib_id) = item.library_track_id.as_deref()
            && item.id == lib_id
            && let Ok(tid) = TrackId::new(lib_id)
        {
            self.action_add_track_id_to_queue(tid, cx);
            return;
        }
        self.action_queue_provider_item(item.to_provider_item(), cx);
    }

    /// Toggle favorite on a unified search item (targeting the local library id
    /// when it is a local-primary track, otherwise the canonical federated item).
    pub(crate) fn action_toggle_unified_favorite(
        &mut self,
        item: &UnifiedSearchItem,
        cx: &mut Context<Self>,
    ) {
        if let Some(lib_id) = item.library_track_id.as_deref()
            && let Ok(tid) = TrackId::new(lib_id)
            && (self.state.catalog.is_track_favorite(&tid) || !item.id.contains('~'))
        {
            self.action_toggle_track_favorite(&tid, cx);
            return;
        }
        if let Some(fav_src) = item.sources.iter().find(|s| {
            TrackId::new(&s.id).is_ok_and(|tid| self.state.catalog.is_track_favorite(&tid))
        }) && let Ok(tid) = TrackId::new(&fav_src.id)
        {
            self.action_toggle_track_favorite(&tid, cx);
            return;
        }
        self.action_toggle_provider_item_favorite(item.to_provider_item(), cx);
    }
}
