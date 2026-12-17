//! Server-backed Auto-Radio (`Autoplay`) UI state: toggle preference, active
//! session tracking, 50-track recent-history ring buffer, and Smart Source
//! Resolver queue badges.

use std::collections::{HashMap, HashSet, VecDeque};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{AutoRadioTrack, ProviderHealth, ProviderStatus, StationEvent, TrackId};

/// Queue tail length at or below which Autoplay asks the server for another batch.
pub const AUTOPLAY_LOW_WATER: usize = 2;

/// Number of recommendations requested per Auto-Radio batch.
pub const AUTOPLAY_BATCH_LIMIT: usize = 10;

/// Maximum number of recently played track ids tracked for server deduplication.
pub const AUTOPLAY_RECENT_CAP: usize = 50;

/// Pure headless-testable state for Autoplay (`POST /api/v1/radio/auto`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoplayState {
    /// Whether Autoplay is enabled (persisted in client preferences, default `true`).
    pub enabled: bool,
    /// Opaque server session id returned by `POST /api/v1/radio/auto` (`start`).
    pub session_id: Option<String>,
    /// Primary recommendation source reported by the server (`yandex`, `library`, `mixed`, ...).
    pub source: Option<String>,
    /// Whether a `start` or `next` Auto-Radio request is currently in flight.
    pub fetching: bool,
    /// Monotonic latest-wins guard for in-flight Auto-Radio requests.
    pub request_seq: u64,
    /// Track ids appended to the queue by the active Autoplay session.
    pub auto_track_ids: HashSet<String>,
    /// `(discovery_source, resolved_source)` per track id returned by Auto-Radio.
    pub resolved_sources: HashMap<String, (String, Option<String>)>,
    /// Bounded recent-play ring buffer (most recent first, capped at 50).
    pub recent_track_ids: VecDeque<String>,
    /// Last feedback reported for a track in this session to avoid duplicate skips.
    pub last_feedback: Option<(String, StationEvent)>,
}

impl Default for AutoplayState {
    fn default() -> Self {
        Self {
            enabled: true,
            session_id: None,
            source: None,
            fetching: false,
            request_seq: 0,
            auto_track_ids: HashSet::new(),
            resolved_sources: HashMap::new(),
            recent_track_ids: VecDeque::new(),
            last_feedback: None,
        }
    }
}

impl AutoplayState {
    /// Record `track_id` as recently played (deduplicated, most recent first, cap 50).
    pub fn record_played(&mut self, track_id: &str) {
        if let Some(pos) = self.recent_track_ids.iter().position(|id| id == track_id) {
            self.recent_track_ids.remove(pos);
        }
        self.recent_track_ids.push_front(track_id.to_owned());
        while self.recent_track_ids.len() > AUTOPLAY_RECENT_CAP {
            self.recent_track_ids.pop_back();
        }
    }

    /// Snapshot recently played track ids for the next server request.
    pub fn recent_ids(&self) -> Vec<String> {
        self.recent_track_ids.iter().cloned().collect()
    }

    /// Mark an Auto-Radio `start` or `next` request as in flight and return its sequence.
    pub fn begin_request(&mut self) -> u64 {
        self.request_seq = self.request_seq.wrapping_add(1);
        self.fetching = true;
        self.request_seq
    }

    /// Drop the active Autoplay session while keeping [`Self::enabled`] and recent history.
    pub fn reset_session(&mut self) {
        self.request_seq = self.request_seq.wrapping_add(1);
        self.session_id = None;
        self.source = None;
        self.fetching = false;
        self.auto_track_ids.clear();
        self.resolved_sources.clear();
        self.last_feedback = None;
    }

    /// Record a server batch and return only fresh tracks not already present in `queue_ids`.
    pub fn absorb(
        &mut self,
        session_id: String,
        source: String,
        items: Vec<AutoRadioTrack>,
        queue_ids: &[TrackId],
    ) -> Vec<AutoRadioTrack> {
        self.session_id = Some(session_id);
        self.source = Some(source);
        self.fetching = false;
        let queued: HashSet<&str> = queue_ids.iter().map(TrackId::as_str).collect();
        let mut batch_seen = HashSet::new();
        let mut fresh = Vec::new();
        for item in items {
            if queued.contains(item.id.as_str())
                || self.auto_track_ids.contains(&item.id)
                || !batch_seen.insert(item.id.clone())
            {
                continue;
            }
            self.auto_track_ids.insert(item.id.clone());
            self.resolved_sources.insert(
                item.id.clone(),
                (item.discovery_source.clone(), item.resolved_source.clone()),
            );
            fresh.push(item);
        }
        fresh
    }

    /// Whether `track_id` was appended by the current Autoplay session.
    pub fn owns(&self, track_id: &str) -> bool {
        self.auto_track_ids.contains(track_id)
    }

    /// Whether Autoplay should fetch another batch given the queue tail length.
    pub const fn wants_refill(
        &self,
        remaining_after_current: usize,
        has_station: bool,
        repeat_active: bool,
    ) -> bool {
        self.enabled
            && !self.fetching
            && !has_station
            && !repeat_active
            && remaining_after_current <= AUTOPLAY_LOW_WATER
    }

    /// Feedback already sent for `track_id` in this session, if any.
    pub fn feedback_for(&self, track_id: &str) -> Option<StationEvent> {
        self.last_feedback
            .as_ref()
            .filter(|(t, _)| t == track_id)
            .map(|(_, e)| *e)
    }

    /// Queue row chip label highlighting Smart Source Resolver upgrades or Autoplay-added tracks.
    pub fn queue_badge_for(
        &self,
        track_id: &TrackId,
        provider_name: impl Fn(&str) -> String,
    ) -> Option<String> {
        if let Some((discovery, Some(resolved))) = self.resolved_sources.get(track_id.as_str())
            && !resolved.is_empty()
            && !resolved.eq_ignore_ascii_case(discovery)
        {
            if resolved.eq_ignore_ascii_case("library") {
                return Some("from Library".to_owned());
            }
            return Some(format!("via {}", provider_name(resolved)));
        }
        if self.owns(track_id.as_str()) && !track_id.is_remote() {
            return Some("Radio".to_owned());
        }
        None
    }
}

/// Whether `provider` can launch a personal "My wave" station right now.
pub fn provider_personal_wave_ready(provider: &ProviderStatus) -> bool {
    provider.health == ProviderHealth::Ready
        && (!provider.auth_kind.requires_account() || provider.account_linked)
        && provider.has_capability(capability::STATION)
}

/// Pick the best ready, linked provider for launching a personal "My wave"
/// station, preferring Yandex Music when present.
pub fn preferred_wave_provider(providers: &[ProviderStatus]) -> Option<&ProviderStatus> {
    if let Some(ym) = providers
        .iter()
        .find(|p| p.id == "yandex" && provider_personal_wave_ready(p))
    {
        return Some(ym);
    }
    providers.iter().find(|p| provider_personal_wave_ready(p))
}
