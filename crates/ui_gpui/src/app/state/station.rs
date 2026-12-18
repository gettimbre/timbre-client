//! Station (wave) session state and the spring pulse of its feedback buttons.

use crate::app::motion::{STAGE_TAB_OMEGA, Spring, UNIT_EPS_POS, UNIT_EPS_VEL};
use std::time::Instant;
use timbre_client_kernel::{EntityKind, ProviderItem, StationEvent};

/// Queue tail length below which a station asks for its next batch.
pub const STATION_LOW_WATER: usize = 2;

/// One running provider station (wave) feeding the play queue.
#[derive(Clone, Debug, PartialEq)]
pub struct StationSession {
    /// Provider serving the station.
    pub provider: String,
    /// Seed item; `None` is the personal wave.
    pub seed: Option<(String, EntityKind)>,
    /// Heading shown on the station card.
    pub label: String,
    /// Server session token once the first batch arrived.
    pub session: Option<String>,
    /// Every track id the station has fed into the queue.
    pub track_ids: Vec<String>,
    /// A start or next request is in flight.
    pub fetching: bool,
    /// Last feedback acknowledged per track, the static cue behind the pulse.
    pub last_feedback: Option<(String, StationEvent)>,
}

impl StationSession {
    /// A station that is starting.
    pub fn starting(provider: String, seed: Option<(String, EntityKind)>, label: String) -> Self {
        Self {
            provider,
            seed,
            label,
            session: None,
            track_ids: Vec::new(),
            fetching: true,
            last_feedback: None,
        }
    }

    /// Record a batch and return the tracks not fed before; stations repeat items.
    pub fn absorb(&mut self, session: String, items: Vec<ProviderItem>) -> Vec<ProviderItem> {
        self.session = Some(session);
        self.fetching = false;
        let mut fresh = Vec::new();
        for item in items {
            let same_provider = item
                .id
                .split_once('~')
                .is_some_and(|(p, native)| p == self.provider && !native.is_empty());
            if item.kind == EntityKind::Track && same_provider && !self.owns(&item.id) {
                self.track_ids.push(item.id.clone());
                fresh.push(item);
            }
        }
        fresh
    }

    /// Whether `track_id` came from this station.
    pub fn owns(&self, track_id: &str) -> bool {
        self.track_ids.iter().any(|t| t == track_id)
    }

    /// Whether the queue tail after the current track is short enough to refill.
    pub fn wants_more(&self, remaining_after_current: usize) -> bool {
        !self.fetching && self.session.is_some() && remaining_after_current < STATION_LOW_WATER
    }

    /// Feedback already given for `track_id`, if any.
    pub fn feedback_for(&self, track_id: &str) -> Option<StationEvent> {
        self.last_feedback
            .as_ref()
            .filter(|(t, _)| t == track_id)
            .map(|(_, e)| *e)
    }
}

/// Spring response of a station feedback button: the acknowledged icon
/// regrows from `0.25` to full scale.
#[derive(Clone, Copy, Debug)]
pub struct FeedbackPulse {
    event: Option<StationEvent>,
    spring: Spring,
    started: bool,
}

impl Default for FeedbackPulse {
    fn default() -> Self {
        Self {
            event: None,
            spring: Spring::new_with_params(
                1.0,
                Instant::now(),
                STAGE_TAB_OMEGA,
                UNIT_EPS_POS,
                UNIT_EPS_VEL,
            ),
            started: true,
        }
    }
}

impl FeedbackPulse {
    /// Minimum icon scale at the start of the response.
    pub const FROM_SCALE: f32 = 0.25;

    /// Arm the response for `event`; reduced motion shows the end state only.
    pub fn trigger(&mut self, event: StationEvent, reduce_motion: bool) {
        if reduce_motion {
            self.event = None;
            return;
        }
        self.event = Some(event);
        self.started = false;
    }

    /// `(event, icon_scale)` while the response is in flight.
    pub fn sample(&mut self, now: Instant) -> Option<(StationEvent, f32)> {
        let event = self.event?;
        if !self.started {
            self.spring.snap(0.0, now);
            let _ = self.spring.retarget(1.0, now);
            self.started = true;
            return Some((event, Self::FROM_SCALE));
        }
        if self.spring.settled(now) {
            self.event = None;
            return None;
        }
        let (p, _) = self.spring.sample(now);
        Some((
            event,
            Self::FROM_SCALE + (1.0 - Self::FROM_SCALE) * p.clamp(0.0, 1.0),
        ))
    }
}
