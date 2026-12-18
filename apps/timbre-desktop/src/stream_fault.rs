//! Last failed range request of a track. The decoder only sees an I/O error, so
//! the HTTP status and server code are kept here for the playback report.

use std::sync::{Mutex, PoisonError};
use timbre_client_kernel::{ClientFailure, TrackId};

static LAST: Mutex<Option<(TrackId, ClientFailure)>> = Mutex::new(None);

pub(crate) fn record(track_id: &TrackId, failure: &ClientFailure) {
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) =
        Some((track_id.clone(), failure.clone()));
}

pub(crate) fn take(track_id: &TrackId) -> Option<Box<ClientFailure>> {
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.as_ref().is_some_and(|(id, _)| id == track_id) {
        return last.take().map(|(_, failure)| Box::new(failure));
    }
    None
}
