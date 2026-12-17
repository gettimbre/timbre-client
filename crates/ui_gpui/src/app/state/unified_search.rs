//! Headless-testable state for unified deduplicated search (`SearchScope::All`),
//! inline source switcher expansion, and ordered playback fallback chains.

use std::time::Instant;
use timbre_client_kernel::{
    Track, TrackId, UnifiedSearchItem, UnifiedSearchResponse, UnifiedSourceStatus,
};

/// State for debounced unified search (`GET /api/v1/search/unified`).
#[derive(Debug, Default)]
pub struct UnifiedSearchState {
    /// Trimmed query that produced [`Self::items`] (or is currently in flight).
    pub query: String,
    /// Server-returned deduplicated items for [`Self::query`].
    pub items: Vec<UnifiedSearchItem>,
    /// Per-source timing and degradation statuses from the last server response.
    pub source_statuses: Vec<UnifiedSourceStatus>,
    /// Optional non-fatal degradation notice (for example when one provider timed out).
    pub degraded: Option<String>,
    /// Optional non-blocking error banner when unified search failed completely.
    pub error: Option<String>,
    /// `true` while a unified search request is in flight.
    pub loading: bool,
    /// Timestamp when the active unified search began (gates quiet loading hint).
    pub started_at: Option<Instant>,
    /// Latest-wins monotonic sequence number for debounced requests.
    pub seq: u64,
    /// Canonical item id whose inline source switcher strip is currently expanded.
    pub expanded_source_picker: Option<String>,
    /// Remaining playable alternative sources for the currently starting track.
    pub active_playback_fallbacks: Option<(TrackId, Vec<Track>)>,
}

impl UnifiedSearchState {
    /// Advance the latest-wins sequence and start tracking a new query.
    pub fn begin_request(&mut self, query: String, now: Instant) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        if self.query != query {
            self.items.clear();
            self.source_statuses.clear();
            self.expanded_source_picker = None;
        }
        self.query = query;
        self.loading = true;
        self.started_at = Some(now);
        self.degraded = None;
        self.error = None;
        self.seq
    }

    /// Apply a completed server response only when `seq` is still latest.
    pub fn apply_response(&mut self, seq: u64, resp: UnifiedSearchResponse) -> bool {
        if self.seq != seq {
            return false;
        }
        self.loading = false;
        self.started_at = None;
        self.query = resp.query;
        self.items = resp.items;
        self.source_statuses = resp.sources;
        self.degraded = resp.degraded;
        self.error = None;
        true
    }

    /// Record a non-blocking failure only when `seq` is still latest.
    pub fn apply_error(&mut self, seq: u64, message: Option<String>) -> bool {
        if self.seq != seq {
            return false;
        }
        self.loading = false;
        self.started_at = None;
        self.error = message;
        true
    }

    /// Clear cached unified search items and cancel any in-flight sequence.
    pub fn clear(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        self.query.clear();
        self.items.clear();
        self.source_statuses.clear();
        self.degraded = None;
        self.error = None;
        self.loading = false;
        self.started_at = None;
        self.expanded_source_picker = None;
    }

    /// Toggle the inline source switcher strip for `item_id`.
    pub fn toggle_source_picker(&mut self, item_id: &str) {
        if self.expanded_source_picker.as_deref() == Some(item_id) {
            self.expanded_source_picker = None;
        } else {
            self.expanded_source_picker = Some(item_id.to_owned());
        }
    }

    /// Store ordered playable fallback alternatives for `primary_id`.
    pub fn set_playback_fallbacks(&mut self, primary_id: TrackId, alternatives: Vec<Track>) {
        if alternatives.is_empty() {
            self.active_playback_fallbacks = None;
        } else {
            self.active_playback_fallbacks = Some((primary_id, alternatives));
        }
    }

    /// Pop the next playable alternative when `failed_id` fails to start, advancing
    /// the active fallback chain key to the newly attempted track id.
    pub fn take_next_playback_fallback(&mut self, failed_id: &TrackId) -> Option<Track> {
        let (active_id, mut remaining) = self.active_playback_fallbacks.take()?;
        if &active_id != failed_id || remaining.is_empty() {
            return None;
        }
        let next = remaining.remove(0);
        if !remaining.is_empty() {
            self.active_playback_fallbacks = Some((next.id.clone(), remaining));
        }
        Some(next)
    }

    /// Clear any pending fallback chain once playback starts cleanly.
    pub fn clear_playback_fallbacks(&mut self) {
        self.active_playback_fallbacks = None;
    }
}
