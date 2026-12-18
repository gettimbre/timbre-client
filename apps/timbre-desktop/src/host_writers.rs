//! Coalescing background writers for preferences, the remote play queue, and the
//! outbox.

use crate::coalescing::CoalescingSlot;
use crate::events::log_events;
use crate::host::{ActiveServer, RemotePlayQueueJob};
use crate::host_outbox::flush_outbox_for_session;
use std::sync::{Arc, RwLock};
use timbre_client_kernel::{Backend, Fallible, Level, LogValue, Logger, ServerId};
use timbre_edge_storage::{ClientPrefsRecord, SqliteStorage};

pub(crate) type BackgroundWriters = (
    Arc<CoalescingSlot<ClientPrefsRecord>>,
    Arc<CoalescingSlot<RemotePlayQueueJob>>,
    Arc<CoalescingSlot<ServerId>>,
);

pub(crate) fn spawn_background_writers(
    storage: &Arc<SqliteStorage>,
    session: &Arc<RwLock<Option<ActiveServer>>>,
    logger: &Arc<dyn Logger>,
) -> Fallible<BackgroundWriters> {
    let prefs_storage = Arc::clone(storage);
    let prefs_logger = Arc::clone(logger);
    let prefs_writer = CoalescingSlot::spawn("timbre-prefs-writer", move |rec| {
        if let Err(err) = prefs_storage.save_client_prefs(&rec) {
            prefs_logger.emit(
                Level::Warn,
                log_events::PREFS_WRITE_FAILED,
                &[("code", err.code.as_str().log_value())],
            );
        }
    })?;
    let pq_logger = Arc::clone(logger);
    let play_queue_writer = CoalescingSlot::spawn(
        "timbre-queue-sync",
        move |(backend, queue): RemotePlayQueueJob| {
            if let Err(err) = backend.save_play_queue(&queue) {
                pq_logger.emit(
                    Level::Warn,
                    log_events::REMOTE_OP_FAILED,
                    &[
                        ("op", "save_play_queue".log_value()),
                        ("code", err.code.as_str().log_value()),
                    ],
                );
            }
        },
    )?;
    let outbox_session = Arc::clone(session);
    let outbox_storage = Arc::clone(storage);
    let outbox_logger = Arc::clone(logger);
    let outbox_flusher =
        CoalescingSlot::spawn("timbre-outbox-flush", move |server_id: ServerId| {
            flush_outbox_for_session(
                &outbox_session,
                &outbox_storage,
                outbox_logger.as_ref(),
                &server_id,
            );
        })?;
    Ok((prefs_writer, play_queue_writer, outbox_flusher))
}
