//! Offline-safe mutations, playlist updates, scrobbling, and outbox delivery for `DesktopHost`.

use crate::events::log_events;
use crate::host::{ActiveServer, DesktopHost, now_ms};
use std::sync::{PoisonError, RwLock};
use timbre_client_core::{DeliveryOutcome, OutboxOpKind, OutboxQueue, OutboxTargetKind};
use timbre_client_kernel::{
    Backend, CacheStore, ClientFailure, Fallible, FavoriteKind, Level, LogValue, Logger,
    NowPlayingReport, PlayQueue, Playlist, PlaylistCreate, PlaylistId, PlaylistSummary,
    PlaylistUpdate, RecoveryKind, SavePlayQueue, ScrobbleReport, ServerId, TrackId,
};
use timbre_edge_storage::SqliteStorage;

impl DesktopHost {
    pub(crate) fn toggle_favorite_impl(
        &self,
        kind: FavoriteKind,
        entity_id: &str,
        starred: bool,
    ) -> Fallible {
        let online_server = {
            let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
            let active = guard
                .as_ref()
                .ok_or_else(crate::events::failures::not_connected)?;
            let server_id = &active.server.server_id;
            let mut outbox = active.outbox.lock().unwrap_or_else(PoisonError::into_inner);
            self.storage
                .set_local_favorite(server_id, kind, entity_id, starred, now_ms())?;
            let _ = outbox.enqueue_favorite(to_outbox_target(kind), entity_id, starred);
            self.storage.save_outbox(server_id, &outbox.snapshot())?;
            active.backend.as_ref().map(|_| server_id.clone())
        };
        if let Some(server_id) = online_server {
            self.outbox_flusher.enqueue(server_id);
        }
        Ok(())
    }

    pub(crate) fn set_rating_impl(
        &self,
        kind: FavoriteKind,
        entity_id: &str,
        rating: Option<u8>,
    ) -> Fallible {
        let online_server = {
            let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
            let active = guard
                .as_ref()
                .ok_or_else(crate::events::failures::not_connected)?;
            let server_id = &active.server.server_id;
            let mut outbox = active.outbox.lock().unwrap_or_else(PoisonError::into_inner);
            self.storage
                .set_local_rating(server_id, kind, entity_id, rating, now_ms())?;
            let _ = outbox.enqueue_rating(to_outbox_target(kind), entity_id, rating);
            self.storage.save_outbox(server_id, &outbox.snapshot())?;
            active.backend.as_ref().map(|_| server_id.clone())
        };
        if let Some(server_id) = online_server {
            self.outbox_flusher.enqueue(server_id);
        }
        Ok(())
    }

    pub(crate) fn create_playlist_impl(
        &self,
        name: &str,
        track_ids: Vec<TrackId>,
    ) -> Fallible<PlaylistSummary> {
        let (server_id, backend) = self.require_online_backend()?;
        let summary = backend.create_playlist(&PlaylistCreate {
            name: name.to_owned(),
            comment: None,
            public: false,
            track_ids: track_ids.clone(),
        })?;
        let _ = self.storage.save_hydrated_playlist(
            &server_id,
            &Playlist {
                summary: summary.clone(),
                track_ids,
            },
        );
        Ok(summary)
    }

    pub(crate) fn rename_playlist_impl(
        &self,
        playlist_id: &PlaylistId,
        name: &str,
        expected_updated_at_ms: u64,
    ) -> Fallible<PlaylistSummary> {
        let (server_id, backend) = self.require_online_backend()?;
        let updated = backend.update_playlist(
            playlist_id,
            &PlaylistUpdate {
                name: Some(name.to_owned()),
                expected_updated_at_ms: Some(expected_updated_at_ms),
                ..PlaylistUpdate::default()
            },
        )?;
        if let Ok(full) = backend.playlist(playlist_id) {
            let _ = self.storage.save_hydrated_playlist(&server_id, &full);
        }
        Ok(updated)
    }

    pub(crate) fn save_play_queue_impl(&self, queue: &SavePlayQueue) -> Fallible {
        let (server_id, backend_opt) = self.active_backend()?;
        let local = PlayQueue {
            track_ids: queue.track_ids.clone(),
            current_index: queue.current_index,
            position_ms: queue.position_ms,
            changed_by: queue
                .client
                .clone()
                .unwrap_or_else(|| "timbre-desktop".to_owned()),
            changed_at_ms: now_ms(),
        };
        self.storage.save_local_play_queue(&server_id, &local)?;
        if let Some(backend) = backend_opt {
            // Serialize remote queue writes latest-wins so rapid edits cannot
            // overwrite newer queue state out-of-order.
            self.play_queue_writer.enqueue((backend, queue.clone()));
        }
        Ok(())
    }

    pub(crate) fn report_now_playing_impl(&self, track_id: &TrackId, position_ms: u64) -> Fallible {
        let (_, backend_opt) = self.active_backend()?;
        if let Some(backend) = backend_opt {
            let _ = backend.now_playing(&NowPlayingReport {
                track_id: track_id.clone(),
                position_ms: Some(position_ms),
                client: Some("timbre-desktop".to_owned()),
            });
        }
        Ok(())
    }

    pub(crate) fn submit_scrobble_impl(&self, track_id: &TrackId, played_at_ms: u64) -> Fallible {
        let online_server = {
            let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
            let active = guard
                .as_ref()
                .ok_or_else(crate::events::failures::not_connected)?;
            let server_id = &active.server.server_id;
            let mut outbox = active.outbox.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = outbox.enqueue_scrobble(track_id.clone(), played_at_ms);
            self.storage.save_outbox(server_id, &outbox.snapshot())?;
            active.backend.as_ref().map(|_| server_id.clone())
        };
        if let Some(server_id) = online_server {
            self.outbox_flusher.enqueue(server_id);
        }
        Ok(())
    }

    pub(crate) fn flush_outbox_best_effort(&self) {
        let Ok((server_id, _)) = self.require_online_backend() else {
            return;
        };
        // Serialize synchronous flushes behind any in-flight background outbox drain.
        self.outbox_flusher.write_sync_override(server_id);
    }

    pub(crate) fn flush_outbox_with(
        &self,
        server_id: &ServerId,
        backend: &dyn Backend,
        outbox: &mut OutboxQueue,
    ) {
        for _ in 0..10_000 {
            let Some(op) = outbox.take_next_for_delivery() else {
                break;
            };
            let outcome = deliver_outbox_op(backend, &op.kind);
            let deferred = matches!(outcome, DeliveryOutcome::Deferred { .. });
            let retryable = matches!(outcome, DeliveryOutcome::Retryable { .. });
            let dead = outbox.record_outcome(op.seq, outcome);
            let _ = self.storage.save_outbox(server_id, &outbox.snapshot());
            let still_retrying = retryable && dead.is_none();
            if let Some(entry) = dead {
                self.logger.emit(
                    Level::Warn,
                    log_events::OUTBOX_DEAD_LETTER,
                    &[
                        ("seq", entry.op.seq.log_value()),
                        ("reason", entry.reason.as_str().log_value()),
                    ],
                );
            }
            if deferred || still_retrying {
                break;
            }
        }
    }
}

pub(crate) fn flush_outbox_for_session(
    session: &RwLock<Option<ActiveServer>>,
    storage: &SqliteStorage,
    logger: &dyn Logger,
    server_id: &ServerId,
) {
    let backend = {
        let guard = session.read().unwrap_or_else(PoisonError::into_inner);
        let Some(active) = guard.as_ref() else {
            return;
        };
        if active.server.server_id != *server_id {
            return;
        }
        let Some(backend) = active.backend.clone() else {
            return;
        };
        backend
    };

    for _ in 0..10_000 {
        let next_op = {
            let guard = session.read().unwrap_or_else(PoisonError::into_inner);
            let Some(active) = guard.as_ref() else {
                return;
            };
            if active.server.server_id != *server_id {
                return;
            }
            active
                .outbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take_next_for_delivery()
        };
        let Some(op) = next_op else {
            break;
        };

        let outcome = deliver_outbox_op(backend.as_ref(), &op.kind);
        let deferred = matches!(outcome, DeliveryOutcome::Deferred { .. });
        let retryable = matches!(outcome, DeliveryOutcome::Retryable { .. });
        let dead = {
            let guard = session.read().unwrap_or_else(PoisonError::into_inner);
            let Some(active) = guard.as_ref() else {
                return;
            };
            if active.server.server_id != *server_id {
                return;
            }
            let mut outbox = active.outbox.lock().unwrap_or_else(PoisonError::into_inner);
            let dead = outbox.record_outcome(op.seq, outcome);
            let _ = storage.save_outbox(server_id, &outbox.snapshot());
            dead
        };
        let still_retrying = retryable && dead.is_none();
        if let Some(entry) = dead {
            logger.emit(
                Level::Warn,
                log_events::OUTBOX_DEAD_LETTER,
                &[
                    ("seq", entry.op.seq.log_value()),
                    ("reason", entry.reason.as_str().log_value()),
                ],
            );
        }
        if deferred || still_retrying {
            break;
        }
    }
}

fn deliver_outbox_op(backend: &dyn Backend, kind: &OutboxOpKind) -> DeliveryOutcome {
    let result = match kind {
        OutboxOpKind::SetFavorite { kind, id, starred } => {
            backend.set_favorite(from_outbox_target(*kind), id, *starred)
        }
        OutboxOpKind::SetRating { kind, id, rating } => {
            backend.set_rating(from_outbox_target(*kind), id, *rating)
        }
        OutboxOpKind::Scrobble {
            track_id,
            played_at_ms,
            op_id,
        } => backend.scrobble(&ScrobbleReport {
            track_id: track_id.clone(),
            played_at_ms: Some(*played_at_ms),
            op_id: Some(op_id.clone()),
            client: Some("timbre-desktop".to_owned()),
        }),
        OutboxOpKind::UpdatePlaylist {
            playlist_id,
            expected_updated_at_ms,
            replace_track_ids,
            add_track_ids,
            remove_indices,
        } => backend
            .update_playlist(
                playlist_id,
                &PlaylistUpdate {
                    expected_updated_at_ms: *expected_updated_at_ms,
                    replace_track_ids: replace_track_ids.clone(),
                    add_track_ids: add_track_ids.clone(),
                    remove_indices: remove_indices.clone(),
                    ..PlaylistUpdate::default()
                },
            )
            .map(|_| ()),
    };
    classify_delivery_result(result)
}

fn classify_delivery_result(result: Result<(), Box<ClientFailure>>) -> DeliveryOutcome {
    match result {
        Ok(()) => DeliveryOutcome::Delivered,
        Err(err) if err.recovery == RecoveryKind::NotFound => DeliveryOutcome::NotFound {
            reason: err.public_message,
        },
        Err(err) if err.recovery == RecoveryKind::Conflict => DeliveryOutcome::Conflict {
            reason: err.public_message,
        },
        Err(err)
            if matches!(
                err.recovery,
                RecoveryKind::AuthRevoked | RecoveryKind::Offline
            ) || (err.recovery == RecoveryKind::ServerUnreachable
                && err
                    .http_status
                    .is_none_or(|s| matches!(s, 408 | 429 | 502 | 503 | 504))) =>
        {
            DeliveryOutcome::Deferred {
                reason: err.public_message,
            }
        }
        Err(err)
            if err
                .http_status
                .is_some_and(|s| (400..500).contains(&s) && !matches!(s, 401 | 408 | 429)) =>
        {
            DeliveryOutcome::Rejected {
                reason: err.public_message,
            }
        }
        Err(err) => DeliveryOutcome::Retryable {
            reason: err.public_message,
        },
    }
}

const fn to_outbox_target(kind: FavoriteKind) -> OutboxTargetKind {
    match kind {
        FavoriteKind::Track => OutboxTargetKind::Track,
        FavoriteKind::Album => OutboxTargetKind::Album,
        FavoriteKind::Artist => OutboxTargetKind::Artist,
    }
}

const fn from_outbox_target(kind: OutboxTargetKind) -> FavoriteKind {
    match kind {
        OutboxTargetKind::Track => FavoriteKind::Track,
        OutboxTargetKind::Album => FavoriteKind::Album,
        OutboxTargetKind::Artist => FavoriteKind::Artist,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::failures::NOT_CONNECTED;

    fn classify(rec: RecoveryKind, status: Option<u16>) -> DeliveryOutcome {
        let mut e = ClientFailure::new(NOT_CONNECTED, rec, "err");
        if let Some(s) = status {
            e = e.with_http_status(s);
        }
        classify_delivery_result(Err(Box::new(e)))
    }

    #[test]
    fn outage_unreachable_failures_defer_without_burning_attempts() {
        let mut outbox = OutboxQueue::new("desktop", 99);
        let seq = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
        for i in 0..20 {
            let status = (i % 2 == 1).then_some(503);
            let outcome = classify(RecoveryKind::ServerUnreachable, status);
            assert!(outbox.record_outcome(seq, outcome).is_none());
        }
        assert_eq!(outbox.pending_len(), 1);
        assert_eq!(outbox.dead_letters().len(), 0);
        assert_eq!(outbox.peek().unwrap().attempts, 0);
        assert!(matches!(
            classify(RecoveryKind::ServerUnreachable, Some(500)),
            DeliveryOutcome::Retryable { .. }
        ));
        assert!(matches!(
            classify(RecoveryKind::Internal, Some(400)),
            DeliveryOutcome::Rejected { .. }
        ));
    }
}
