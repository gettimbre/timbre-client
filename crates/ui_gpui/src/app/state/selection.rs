//! Stale-safe asynchronous selection slot (`Selection<Id, T>`) ensuring late
//! background loads never overwrite a newer user selection and driving the
//! 400 ms loading-hint grace window.

use crate::app::motion::LOADING_HINT_DELAY;
use std::time::Instant;

/// Asynchronous hydration phase for a [`Selection`] slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadPhase {
    /// No entity has been requested yet.
    Empty,
    /// Request is in flight within the 400 ms grace period (render blank body).
    Grace,
    /// Request has been in flight for at least 400 ms (render quiet loading hint).
    Slow,
    /// Hydrated detail matching the active requested id is ready.
    Ready,
}

/// Tracks the latest requested entity id alongside its hydrated detail value.
#[derive(Debug)]
pub struct Selection<Id, T> {
    requested: Option<Id>,
    requested_at: Option<Instant>,
    loaded: Option<T>,
}

impl<Id, T> Default for Selection<Id, T> {
    fn default() -> Self {
        Self {
            requested: None,
            requested_at: None,
            loaded: None,
        }
    }
}

impl<Id: PartialEq + Clone, T> Selection<Id, T> {
    /// Currently requested entity id.
    pub fn id(&self) -> Option<&Id> {
        self.requested.as_ref()
    }

    /// Currently loaded detail value matching [`Self::id`], if hydrated.
    pub fn value(&self) -> Option<&T> {
        self.loaded.as_ref()
    }

    /// Returns `true` when `id` is the active requested selection.
    pub fn is_current(&self, id: &Id) -> bool {
        self.requested.as_ref() == Some(id)
    }

    /// Current loading phase at `now` (`Empty`, `Grace`, `Slow`, or `Ready`).
    pub fn phase(&self, now: Instant) -> LoadPhase {
        if self.loaded.is_some() {
            return LoadPhase::Ready;
        }
        if self.requested.is_none() {
            return LoadPhase::Empty;
        }
        if self
            .requested_at
            .is_some_and(|at| now.saturating_duration_since(at) >= LOADING_HINT_DELAY)
        {
            LoadPhase::Slow
        } else {
            LoadPhase::Grace
        }
    }

    /// Record a new user selection at `Instant::now()`.
    pub fn request(&mut self, id: Id) {
        self.request_at(id, Instant::now());
    }

    /// Record a new user selection at explicit timestamp `now`. Clears any stale
    /// loaded detail when switching to a different id; re-requesting the same id
    /// preserves any already-hydrated value and timestamp.
    pub fn request_at(&mut self, id: Id, now: Instant) {
        if self.requested.as_ref() != Some(&id) {
            self.loaded = None;
            self.requested_at = Some(now);
            self.requested = Some(id);
        } else if self.loaded.is_none() && self.requested_at.is_none() {
            self.requested_at = Some(now);
        }
    }

    /// Apply a background load result only when `id` is still the active
    /// requested selection. Returns `true` if applied.
    pub fn resolve(&mut self, id: &Id, value: T) -> bool {
        if self.requested.as_ref() == Some(id) {
            self.loaded = Some(value);
            self.requested_at = None;
            true
        } else {
            false
        }
    }

    /// Apply a library-refresh default/re-hydration result only if the user has
    /// not changed the requested id since the refresh started.
    pub fn resolve_refresh(&mut self, expected_before: Option<&Id>, id: Id, value: T) -> bool {
        if self.requested.as_ref() == expected_before {
            self.requested = Some(id);
            self.loaded = Some(value);
            self.requested_at = None;
            true
        } else {
            false
        }
    }

    /// Clear both requested id and hydrated value.
    pub fn clear(&mut self) {
        self.requested = None;
        self.requested_at = None;
        self.loaded = None;
    }

    /// Clear selection only if `id` matches the active requested id.
    pub fn clear_if(&mut self, id: &Id) {
        if self.requested.as_ref() == Some(id) {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn late_result_for_old_selection_is_dropped_and_new_request_clears_stale_detail() {
        let t0 = Instant::now();
        let mut sel: Selection<u32, &'static str> = Selection::default();
        assert_eq!(sel.phase(t0), LoadPhase::Empty);
        sel.request_at(1, t0);
        assert_eq!(sel.phase(t0 + Duration::from_millis(100)), LoadPhase::Grace);
        assert_eq!(sel.phase(t0 + Duration::from_millis(400)), LoadPhase::Slow);
        assert!(sel.resolve(&1, "album-1"));
        assert_eq!(sel.value(), Some(&"album-1"));
        assert_eq!(sel.phase(t0 + Duration::from_millis(500)), LoadPhase::Ready);

        // Re-requesting the same id keeps Ready intact.
        sel.request_at(1, t0 + Duration::from_millis(600));
        assert_eq!(sel.phase(t0 + Duration::from_millis(600)), LoadPhase::Ready);

        // Selecting item 2 immediately clears item 1's detail so no stale flash occurs.
        let t1 = t0 + Duration::from_millis(700);
        sel.request_at(2, t1);
        assert_eq!(sel.id(), Some(&2));
        assert_eq!(sel.value(), None);
        assert_eq!(sel.phase(t1), LoadPhase::Grace);

        // Late response for item 1 must be ignored.
        assert!(!sel.resolve(&1, "stale-album-1"));
        assert_eq!(sel.value(), None);

        // Matching response for item 2 lands cleanly.
        assert!(sel.resolve(&2, "album-2"));
        assert_eq!(sel.value(), Some(&"album-2"));

        // Refresh that started while selection was 1 must not overwrite selection 2.
        assert!(!sel.resolve_refresh(Some(&1), 1, "refreshed-1"));
        assert_eq!(sel.id(), Some(&2));
        assert_eq!(sel.value(), Some(&"album-2"));
    }
}
