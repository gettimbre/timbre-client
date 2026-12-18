//! Last failed range request of each recent track. The decoder only sees an I/O
//! error, so the HTTP status and server code are kept here for the playback
//! report. The preload of the next track fails next to the playing one, so
//! both need a slot.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use timbre_client_kernel::{ClientFailure, TrackId};

const MAX_FAULTS: usize = 8;

static FAULTS: Mutex<VecDeque<(TrackId, ClientFailure)>> = Mutex::new(VecDeque::new());

pub(crate) fn record(track_id: &TrackId, failure: &ClientFailure) {
    let mut faults = FAULTS.lock().unwrap_or_else(PoisonError::into_inner);
    faults.retain(|(id, _)| id != track_id);
    if faults.len() >= MAX_FAULTS {
        faults.pop_front();
    }
    faults.push_back((track_id.clone(), failure.clone()));
}

pub(crate) fn take(track_id: &TrackId) -> Option<Box<ClientFailure>> {
    let mut faults = FAULTS.lock().unwrap_or_else(PoisonError::into_inner);
    let at = faults.iter().position(|(id, _)| id == track_id)?;
    faults.remove(at).map(|(_, failure)| Box::new(failure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::failures;

    #[test]
    fn a_failing_preload_does_not_hide_the_fault_of_the_playing_track() {
        let active = TrackId::new("fault-active").expect("track id");
        let next = TrackId::new("fault-next").expect("track id");
        record(&active, &failures::offline_unsupported("active"));
        record(&next, &failures::offline_unsupported("next"));
        let message = |id: &TrackId| take(id).map(|f| f.public_message);
        assert_eq!(message(&active).as_deref(), Some("active"));
        assert_eq!(message(&active), None, "reported once");
        assert_eq!(message(&next).as_deref(), Some("next"));
    }
}
