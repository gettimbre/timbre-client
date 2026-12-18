//! Epoch-gated fetch bookkeeping behind [`crate::app::art_cache::ArtGpuCache`]:
//! in-flight and queued bitmasks, a bulk lane and a focal lane, confirmed
//! misses with a TTL, and transient-failure backoff.

use crate::app::art_cache::ArtSize;
use crate::app::art_lru::{TransientBackoff, clear_bit, prune_expired_slots};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use timbre_client_kernel::ArtId;

/// Concurrent bulk artwork fetches (list rows, grids) spawned from the UI.
pub const MAX_CONCURRENT_ART_FETCHES: usize = 10;
/// Extra slots only focal covers may take, so the now-playing cover never
/// waits behind a full page of search thumbnails.
pub const FOCAL_ART_RESERVE: usize = 2;
const MAX_QUEUED_ART_FETCHES: usize = 64;
const MISSING_ART_TTL: Duration = Duration::from_secs(300);

/// Pure GPUI-independent epoch and bitmask tracker for in-flight, bounded
/// queued, and TTL-expiring confirmed-missing artwork fetches.
#[derive(Debug, Default)]
pub struct ArtFetchTracker {
    epoch: u64,
    active_count: usize,
    in_flight: HashMap<ArtId, u8>,
    queued: HashMap<ArtId, u8>,
    pending_queue: VecDeque<(ArtId, ArtSize)>,
    focal_queue: VecDeque<(ArtId, ArtSize)>,
    missing: HashMap<ArtId, [Option<Instant>; 3]>,
    backoff: TransientBackoff<ArtId>,
}

impl ArtFetchTracker {
    /// Current cache epoch (incremented on every full teardown).
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    fn is_missing_fresh(&self, art_id: &ArtId, size: ArtSize, now: Instant) -> bool {
        self.missing
            .get(art_id)
            .and_then(|slots| slots.get(size.slot()).copied().flatten())
            .is_some_and(|at| now.saturating_duration_since(at) < MISSING_ART_TTL)
    }

    fn is_suppressed(&self, art_id: &ArtId, size: ArtSize, now: Instant) -> bool {
        self.is_missing_fresh(art_id, size, now)
            || self.backoff.is_cooling_down(art_id, size.slot(), now)
    }

    /// Claim `(art_id, size)` if not already cached, in-flight, queued, or
    /// cooling down. Hero covers always take the focal lane.
    pub fn begin(&mut self, art_id: &ArtId, size: ArtSize, already_cached: bool) -> Option<u64> {
        if size == ArtSize::Hero {
            return self.begin_focal(art_id, size, already_cached);
        }
        let bit = size.bit();
        if already_cached
            || self.is_suppressed(art_id, size, Instant::now())
            || has_bit(&self.in_flight, art_id, bit)
            || has_bit(&self.queued, art_id, bit)
        {
            return None;
        }
        if self.active_count < MAX_CONCURRENT_ART_FETCHES {
            return Some(self.claim(art_id, size));
        }
        if self.pending_queue.len() >= MAX_QUEUED_ART_FETCHES
            && let Some((evicted_id, evicted_size)) = self.pending_queue.pop_front()
        {
            clear_bit(&mut self.queued, &evicted_id, evicted_size.bit());
        }
        *self.queued.entry(art_id.clone()).or_insert(0) |= bit;
        self.pending_queue.push_back((art_id.clone(), size));
        None
    }

    /// Like [`Self::begin`] for a cover the user is looking at right now: it may
    /// use the reserved slots and is pulled out of the bulk queue if waiting there.
    pub fn begin_focal(
        &mut self,
        art_id: &ArtId,
        size: ArtSize,
        already_cached: bool,
    ) -> Option<u64> {
        let bit = size.bit();
        if already_cached
            || self.is_suppressed(art_id, size, Instant::now())
            || has_bit(&self.in_flight, art_id, bit)
            || self
                .focal_queue
                .iter()
                .any(|(id, s)| id == art_id && *s == size)
        {
            return None;
        }
        if has_bit(&self.queued, art_id, bit) {
            self.pending_queue
                .retain(|(id, s)| !(id == art_id && *s == size));
            clear_bit(&mut self.queued, art_id, bit);
        }
        if self.active_count < MAX_CONCURRENT_ART_FETCHES + FOCAL_ART_RESERVE {
            return Some(self.claim(art_id, size));
        }
        if self.focal_queue.len() >= MAX_QUEUED_ART_FETCHES {
            let _ = self.focal_queue.pop_front();
        }
        self.focal_queue.push_back((art_id.clone(), size));
        None
    }

    fn claim(&mut self, art_id: &ArtId, size: ArtSize) -> u64 {
        *self.in_flight.entry(art_id.clone()).or_insert(0) |= size.bit();
        self.active_count = self.active_count.saturating_add(1);
        self.epoch
    }

    /// Time left before a transient failure of `(art_id, size)` may retry.
    pub fn retry_in(&self, art_id: &ArtId, size: ArtSize) -> Option<Duration> {
        self.backoff.remaining(art_id, size.slot(), Instant::now())
    }

    /// Time left before the first of all cooling covers may retry.
    pub fn next_retry_in(&self) -> Option<Duration> {
        self.backoff.next_retry(Instant::now())
    }

    /// Pop the next queued artwork request into an active slot if capacity
    /// allows, focal covers first; bulk requests drain newest first.
    pub fn pop_next_queued(&mut self) -> Option<(u64, ArtId, ArtSize)> {
        let now = Instant::now();
        while self.active_count < MAX_CONCURRENT_ART_FETCHES + FOCAL_ART_RESERVE {
            let (art_id, size) = if let Some(next) = self.focal_queue.pop_back() {
                next
            } else if self.active_count < MAX_CONCURRENT_ART_FETCHES {
                let next = self.pending_queue.pop_back()?;
                clear_bit(&mut self.queued, &next.0, next.1.bit());
                next
            } else {
                return None;
            };
            if self.is_suppressed(&art_id, size, now)
                || has_bit(&self.in_flight, &art_id, size.bit())
            {
                continue;
            }
            return Some((self.claim(&art_id, size), art_id, size));
        }
        None
    }

    /// Complete a fetch for `fetch_epoch`, returning `false` when stale.
    pub fn finish(
        &mut self,
        fetch_epoch: u64,
        art_id: &ArtId,
        size: ArtSize,
        not_found: bool,
    ) -> bool {
        if fetch_epoch != self.epoch {
            return false;
        }
        let bit = size.bit();
        if clear_bit(&mut self.in_flight, art_id, bit) {
            self.active_count = self.active_count.saturating_sub(1);
        }
        self.backoff.clear_slot(art_id, size.slot());
        if not_found {
            let now = Instant::now();
            prune_expired_slots(&mut self.missing, now, MISSING_ART_TTL);
            let entry = self
                .missing
                .entry(art_id.clone())
                .or_insert([None, None, None]);
            if let Some(slot) = entry.get_mut(size.slot()) {
                *slot = Some(now);
            }
        } else if let Some(slots) = self.missing.get_mut(art_id)
            && let Some(slot) = slots.get_mut(size.slot())
        {
            *slot = None;
        }
        true
    }

    /// Complete a transient failure with exponential retry backoff (`15s..=120s`).
    pub fn finish_transient(&mut self, fetch_epoch: u64, art_id: &ArtId, size: ArtSize) -> bool {
        if fetch_epoch != self.epoch {
            return false;
        }
        if clear_bit(&mut self.in_flight, art_id, size.bit()) {
            self.active_count = self.active_count.saturating_sub(1);
        }
        self.backoff
            .record_failure(art_id, size.slot(), Instant::now());
        true
    }

    /// Advance epoch and clear all in-flight, queued, missing, and backoff markers.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.active_count = 0;
        self.in_flight.clear();
        self.queued.clear();
        self.pending_queue.clear();
        self.focal_queue.clear();
        self.missing.clear();
        self.backoff.clear();
    }

    /// Clear confirmed-missing and transient backoff markers (e.g. rescan or reconnect).
    pub fn clear_missing(&mut self) {
        self.missing.clear();
        self.backoff.clear();
    }
}

/// The one pending wake-up that lets cooling covers retry.
#[derive(Debug, Default)]
pub(crate) struct ArtRetryTimer {
    deadline: Option<Instant>,
}

impl ArtRetryTimer {
    /// Deadline to sleep until, or `None` when an earlier wake-up is pending.
    pub(crate) fn arm(&mut self, deadline: Instant) -> Option<Instant> {
        if self.deadline.is_some_and(|d| d <= deadline) {
            return None;
        }
        self.deadline = Some(deadline);
        self.deadline
    }

    /// Whether the sleep until `deadline` is still the pending one. A sleep
    /// replaced by an earlier one must not clear the newer deadline.
    pub(crate) fn fire(&mut self, deadline: Instant) -> bool {
        if self.deadline != Some(deadline) {
            return false;
        }
        self.deadline = None;
        true
    }
}

fn has_bit(map: &HashMap<ArtId, u8>, art_id: &ArtId, bit: u8) -> bool {
    map.get(art_id).is_some_and(|mask| mask & bit != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_retry_sleep_does_not_wake_for_the_newer_one() {
        let now = Instant::now();
        let (early, late) = (now + Duration::from_secs(15), now + Duration::from_secs(60));
        let mut timer = ArtRetryTimer::default();
        assert_eq!(timer.arm(late), Some(late));
        assert_eq!(timer.arm(early), Some(early));
        assert_eq!(timer.arm(late), None, "the early wake-up re-arms for it");
        assert!(timer.fire(early));
        assert_eq!(
            timer.arm(now + Duration::from_secs(90)),
            Some(now + Duration::from_secs(90))
        );
        assert!(!timer.fire(late));
        assert!(timer.fire(now + Duration::from_secs(90)));
    }

    #[test]
    fn covers_still_cooling_after_a_wake_up_get_the_next_one() {
        let mut backoff = TransientBackoff::default();
        let now = Instant::now();
        let (a, b) = (ArtId::new("a").unwrap(), ArtId::new("b").unwrap());
        backoff.record_failure(&a, 0, now);
        backoff.record_failure(&b, 0, now + Duration::from_secs(10));
        let first = backoff.next_retry(now).unwrap();
        let woke = now + first;
        assert_eq!(backoff.next_retry(woke), Some(Duration::from_secs(10)));
        assert_eq!(backoff.next_retry(woke + Duration::from_secs(10)), None);
    }
}
