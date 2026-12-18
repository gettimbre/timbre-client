//! State container for the `Home` ("Radio & Mixes") feed and staleness rules.

use timbre_client_kernel::{MixSection, MixSectionState};

/// Refresh cached Home mix sections when older than 10 minutes.
pub const HOME_REFRESH_STALE_MS: u64 = 10 * 60 * 1000;

/// Pure UI state for `Route::Home`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeState {
    /// Cached or freshly fetched sections in feed order.
    pub sections: Vec<MixSection>,
    /// Oldest fetch timestamp across cached sections in ms since epoch.
    pub oldest_fetched_at_ms: Option<u64>,
    /// Whether the server returned `404` for `/api/v1/mixes` (hide Home).
    pub unsupported: bool,
    /// Whether a network refresh is currently in flight.
    pub refreshing: bool,
    /// Whether stored sections have been requested from SQLite at least once.
    pub loaded_stored: bool,
}

impl HomeState {
    /// Whether cached sections are missing or older than [`HOME_REFRESH_STALE_MS`].
    #[must_use]
    pub fn is_stale(&self, now_ms: u64) -> bool {
        let Some(ts) = self.oldest_fetched_at_ms else {
            return true;
        };
        now_ms.saturating_sub(ts) >= HOME_REFRESH_STALE_MS
    }

    /// Merge freshly fetched sections over stored ones: an `ok` section replaces
    /// its stored copy; a `failed`/`timed_out`/`skipped` section preserves stored mixes
    /// while attaching the quiet error notice.
    pub fn apply_fresh(&mut self, fresh: Vec<MixSection>, now_ms: u64) {
        self.refreshing = false;
        self.unsupported = false;
        let mut merged: Vec<MixSection> = Vec::with_capacity(fresh.len());
        for section in fresh {
            if section.state == MixSectionState::Ok {
                merged.push(section);
                continue;
            }
            let prev_mixes = self
                .sections
                .iter()
                .find(|s| s.provider == section.provider)
                .map_or_default(|s| s.mixes.clone());
            merged.push(MixSection {
                mixes: if section.mixes.is_empty() {
                    prev_mixes
                } else {
                    section.mixes
                },
                ..section
            });
        }
        self.sections = merged;
        self.oldest_fetched_at_ms = Some(now_ms);
    }

    /// Whether a section should be rendered at all.
    /// An `ok` section without entries is omitted per the RFC.
    #[must_use]
    pub fn is_section_visible(section: &MixSection) -> bool {
        !(section.state == MixSectionState::Ok && section.mixes.is_empty())
    }
}
