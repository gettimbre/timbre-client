//! State container for the `Home` ("Radio & Mixes") feed and staleness rules.

use crate::host::CachedMixFeed;
use timbre_client_kernel::{MixSection, MixSectionState};

/// Refresh cached Home mix sections when older than 10 minutes.
pub const HOME_REFRESH_STALE_MS: u64 = 10 * 60 * 1000;

/// Network side of the Home feed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HomeLoad {
    /// Nothing in flight.
    #[default]
    Idle,
    /// A refresh is in flight.
    Refreshing,
    /// The last refresh failed as a whole.
    Failed,
}

/// Pure UI state for `Route::Home`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeState {
    /// Cached or freshly fetched sections in feed order.
    pub sections: Vec<MixSection>,
    /// Oldest fetch timestamp across cached sections in ms since epoch.
    pub oldest_fetched_at_ms: Option<u64>,
    /// Whether the server returned `404` for `/api/v1/mixes` (hide Home).
    pub unsupported: bool,
    /// Progress of the last network refresh.
    pub load: HomeLoad,
    /// Whether stored sections have been requested from SQLite at least once.
    pub loaded_stored: bool,
    /// Grows with every account change. A reply requested under another value
    /// may still hold the sections of an account that is gone.
    pub feed_seq: u64,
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

    /// Show the stored sections read under `seq` until fresh ones arrive.
    /// Returns whether anything changed.
    pub fn apply_stored(&mut self, seq: u64, feed: CachedMixFeed) -> bool {
        if self.feed_seq != seq || !self.sections.is_empty() {
            return false;
        }
        self.sections = feed.sections;
        // Once an account changed, the age of the stored feed says nothing
        // about the sections it lacks.
        self.oldest_fetched_at_ms = feed.oldest_fetched_at_ms.filter(|_| seq == 0);
        true
    }

    /// Merge freshly fetched sections over stored ones: an `ok` section replaces
    /// its stored copy; a `failed`/`timed_out`/`skipped` section preserves stored mixes
    /// while attaching the quiet error notice. Without a linked account there
    /// is nothing left to preserve.
    pub fn apply_fresh(&mut self, fresh: Vec<MixSection>, now_ms: u64) {
        self.load = HomeLoad::Idle;
        self.unsupported = false;
        let mut merged: Vec<MixSection> = Vec::with_capacity(fresh.len());
        for section in fresh {
            if section.state == MixSectionState::Ok || section.is_unlinked() {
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

    /// Drop the section of an unlinked or newly linked account and have the
    /// next visit fetch the feed again.
    pub fn account_changed(&mut self, provider: &str) {
        self.sections.retain(|s| s.provider != provider);
        self.oldest_fetched_at_ms = None;
        self.load = HomeLoad::Idle;
        self.feed_seq = self.feed_seq.wrapping_add(1);
    }

    /// Whether a section should be rendered at all.
    /// An `ok` section without entries is omitted per the RFC.
    #[must_use]
    pub fn is_section_visible(section: &MixSection) -> bool {
        !(section.state == MixSectionState::Ok && section.mixes.is_empty())
    }
}
