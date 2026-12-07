//! Stale-safe asynchronous selection slot (`Selection<Id, T>`) ensuring late
//! background loads never overwrite a newer user selection.

/// Tracks the latest requested entity id alongside its hydrated detail value.
#[derive(Debug)]
pub struct Selection<Id, T> {
    requested: Option<Id>,
    loaded: Option<T>,
}

impl<Id, T> Default for Selection<Id, T> {
    fn default() -> Self {
        Self {
            requested: None,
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

    /// Record a new user selection. Clears any stale loaded detail when
    /// switching to a different id so the UI never flashes the previous item.
    pub fn request(&mut self, id: Id) {
        if self.requested.as_ref() != Some(&id) {
            self.loaded = None;
        }
        self.requested = Some(id);
    }

    /// Apply a background load result only when `id` is still the active
    /// requested selection. Returns `true` if applied.
    pub fn resolve(&mut self, id: &Id, value: T) -> bool {
        if self.requested.as_ref() == Some(id) {
            self.loaded = Some(value);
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
            true
        } else {
            false
        }
    }

    /// Clear both requested id and hydrated value.
    pub fn clear(&mut self) {
        self.requested = None;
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

    #[test]
    fn late_result_for_old_selection_is_dropped_and_new_request_clears_stale_detail() {
        let mut sel: Selection<u32, &'static str> = Selection::default();
        sel.request(1);
        assert!(sel.resolve(&1, "album-1"));
        assert_eq!(sel.value(), Some(&"album-1"));

        // Selecting item 2 immediately clears item 1's detail so no stale flash occurs.
        sel.request(2);
        assert_eq!(sel.id(), Some(&2));
        assert_eq!(sel.value(), None);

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
