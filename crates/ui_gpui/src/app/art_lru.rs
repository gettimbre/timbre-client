//! Pure deterministic bounded LRU cache with O(1) cache-hit touch via a
//! monotonic access counter, returning evicted values on capacity overflow.

use std::collections::HashMap;
use std::hash::Hash;

/// Bounded LRU cache returning replaced/evicted values for explicit cleanup.
#[derive(Clone, Debug)]
pub struct BoundedLru<K, V> {
    capacity: usize,
    tick: u64,
    entries: HashMap<K, (V, u64)>,
}

impl<K: Eq + Hash + Clone, V> BoundedLru<K, V> {
    /// Construct an empty LRU capped at `capacity` (minimum `1`).
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            tick: 0,
            entries: HashMap::with_capacity(cap),
        }
    }

    /// Number of entries currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up `key`, promoting it to most-recently-used in O(1).
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let next = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        entry.1 = next;
        Some(&entry.0)
    }

    /// Peek `key` without modifying recency order.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|(val, _)| val)
    }

    /// Insert `(key, value)`, returning any replaced or evicted values so the
    /// caller can free GPU resources immediately.
    pub fn insert(&mut self, key: K, value: V) -> Vec<V> {
        let next = self.next_tick();
        let mut evicted = Vec::new();
        if let Some((prev, _)) = self.entries.insert(key, (value, next)) {
            evicted.push(prev);
            return evicted;
        }
        while self.entries.len() > self.capacity {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, ts))| *ts)
                .map(|(k, _)| k.clone());
            if let Some(old_key) = oldest
                && let Some((val, _)) = self.entries.remove(&old_key)
            {
                evicted.push(val);
            } else {
                break;
            }
        }
        evicted
    }

    /// Drain all entries (used on entity release or server switch).
    pub fn drain_all(&mut self) -> Vec<V> {
        self.entries.drain().map(|(_, (v, _))| v).collect()
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }
}

const INITIAL_RETRY_SECS: u64 = 15;
const MAX_RETRY_SECS: u64 = 120;
const MAX_RETRY_ATTEMPTS: u8 = 4;
const PRUNE_THRESHOLD: usize = 256;

pub(crate) fn clear_bit<K: Eq + Hash>(map: &mut HashMap<K, u8>, key: &K, bit: u8) -> bool {
    let Some(mask) = map.get_mut(key) else {
        return false;
    };
    let had = (*mask & bit) != 0;
    *mask &= !bit;
    if *mask == 0 {
        map.remove(key);
    }
    had
}

/// Prune expired entries from a session-long 3-slot timestamp map when it grows large.
pub(crate) fn prune_expired_slots<K: Eq + Hash>(
    map: &mut HashMap<K, [Option<std::time::Instant>; 3]>,
    now: std::time::Instant,
    ttl: std::time::Duration,
) {
    if map.len() <= PRUNE_THRESHOLD {
        return;
    }
    map.retain(|_, slots| {
        slots
            .iter()
            .any(|slot| slot.is_some_and(|at| now.saturating_duration_since(at) < ttl))
    });
}

/// Per-`(key, size_slot)` exponential backoff tracker preventing frame-rate
/// artwork refetch storms during offline mode or transient network errors.
#[derive(Debug)]
pub(crate) struct TransientBackoff<K: Eq + Hash> {
    slots: HashMap<K, [Option<(std::time::Instant, u8)>; 3]>,
}

impl<K: Eq + Hash> Default for TransientBackoff<K> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash + Clone> TransientBackoff<K> {
    pub(crate) fn is_cooling_down(&self, key: &K, slot: usize, now: std::time::Instant) -> bool {
        self.slots
            .get(key)
            .and_then(|arr| arr.get(slot).copied().flatten())
            .is_some_and(|(until, _)| now < until)
    }

    pub(crate) fn remaining(
        &self,
        key: &K,
        slot: usize,
        now: std::time::Instant,
    ) -> Option<std::time::Duration> {
        self.slots
            .get(key)
            .and_then(|arr| arr.get(slot).copied().flatten())
            .filter(|(_, count)| *count < MAX_RETRY_ATTEMPTS)
            .map(|(until, _)| until.saturating_duration_since(now))
            .filter(|left| !left.is_zero())
    }

    /// Time until the next slot that may still retry comes out of its cooldown.
    pub(crate) fn next_retry(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        self.slots
            .values()
            .flatten()
            .flatten()
            .filter(|(until, count)| *count < MAX_RETRY_ATTEMPTS && now < *until)
            .map(|(until, _)| until.saturating_duration_since(now))
            .min()
    }

    pub(crate) fn record_failure(&mut self, key: &K, slot: usize, now: std::time::Instant) {
        if self.slots.len() > PRUNE_THRESHOLD {
            self.slots
                .retain(|_, arr| arr.iter().any(|c| c.is_some_and(|(until, _)| now < until)));
        }
        let entry = self.slots.entry(key.clone()).or_insert([None, None, None]);
        if let Some(cell) = entry.get_mut(slot) {
            let failures = cell.map_or(0_u8, |(_, count)| count).saturating_add(1);
            let shift = u32::from(failures.saturating_sub(1).min(4));
            let wait_secs = INITIAL_RETRY_SECS
                .saturating_mul(1_u64 << shift)
                .min(MAX_RETRY_SECS);
            *cell = Some((now + std::time::Duration::from_secs(wait_secs), failures));
        }
    }

    pub(crate) fn clear_slot(&mut self, key: &K, slot: usize) {
        if let Some(arr) = self.slots.get_mut(key) {
            if let Some(cell) = arr.get_mut(slot) {
                *cell = None;
            }
            if arr.iter().all(Option::is_none) {
                self.slots.remove(key);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_backoff_stops_reporting_retry_after_max_attempts() {
        let mut backoff = TransientBackoff::default();
        let now = std::time::Instant::now();
        let key = "art-1".to_owned();
        for attempt in 1..MAX_RETRY_ATTEMPTS {
            backoff.record_failure(&key, 0, now);
            assert!(
                backoff.remaining(&key, 0, now).is_some(),
                "attempt {attempt}"
            );
        }
        backoff.record_failure(&key, 0, now);
        assert_eq!(backoff.remaining(&key, 0, now), None);
        assert!(backoff.is_cooling_down(&key, 0, now));
    }
}
