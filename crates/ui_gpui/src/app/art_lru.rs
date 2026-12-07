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
