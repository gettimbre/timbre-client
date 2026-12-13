//! Headless playback queue state machine with non-destructive shuffle,
//! 3-state repeat, and monotonic generation tracking.

pub use crate::queue_types::{PREVIOUS_RESTART_THRESHOLD_MS, RepeatMode, StepPrevious};

use crate::queue_types::fisher_yates;
use std::collections::HashMap;
use timbre_client_kernel::TrackId;

#[derive(Clone, Debug, PartialEq, Eq)]
struct QueueItem {
    uid: u64,
    track: TrackId,
}

/// Ordered playback queue preserving original order across shuffle toggles.
#[derive(Clone, Debug)]
pub struct QueueEngine {
    original: Vec<QueueItem>,
    uid_index: HashMap<u64, usize>,
    shuffled_uids: Option<Vec<u64>>,
    current_pos: Option<usize>,
    repeat: RepeatMode,
    generation_id: u64,
    next_uid: u64,
}

impl Default for QueueEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl QueueEngine {
    /// Create an empty queue at generation `1`.
    pub fn new() -> Self {
        Self {
            original: Vec::new(),
            uid_index: HashMap::new(),
            shuffled_uids: None,
            current_pos: None,
            repeat: RepeatMode::Off,
            generation_id: 1,
            next_uid: 1,
        }
    }

    /// Monotonic token incremented on every queue mutation so lookahead
    /// prefetches and decoders cancel stale work.
    pub fn generation_id(&self) -> u64 {
        self.generation_id
    }

    /// Current repeat mode.
    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat
    }

    /// Update repeat mode and bump generation.
    pub fn set_repeat_mode(&mut self, mode: RepeatMode) {
        if self.repeat != mode {
            self.repeat = mode;
            self.bump_generation();
        }
    }

    /// Whether non-destructive shuffle is currently active.
    pub fn is_shuffled(&self) -> bool {
        self.shuffled_uids.is_some()
    }

    /// Number of tracks currently in the queue.
    pub fn len(&self) -> usize {
        self.original.len()
    }

    /// Returns `true` when the queue contains no tracks.
    pub fn is_empty(&self) -> bool {
        self.original.is_empty()
    }

    /// Index of the active track inside the current playback order.
    pub fn current_index(&self) -> Option<usize> {
        self.current_pos
    }

    /// Active track id, if any.
    pub fn current_track(&self) -> Option<&TrackId> {
        let uid = self.current_uid()?;
        self.track_by_uid(uid)
    }

    /// Visible tracks in current playback order (shuffled when enabled).
    pub fn visible_tracks(&self) -> Vec<TrackId> {
        match &self.shuffled_uids {
            Some(uids) => uids
                .iter()
                .filter_map(|uid| self.track_by_uid(*uid).cloned())
                .collect(),
            None => self
                .original
                .iter()
                .map(|item| item.track.clone())
                .collect(),
        }
    }

    /// Replace the queue with `tracks`, selecting `start_index` when valid.
    pub fn set_queue(
        &mut self,
        tracks: Vec<TrackId>,
        start_index: Option<usize>,
        shuffle_seed: u64,
    ) {
        let was_shuffled = self.shuffled_uids.is_some();
        self.original.clear();
        self.uid_index.clear();
        for (idx, track) in tracks.into_iter().enumerate() {
            let uid = self.alloc_uid();
            self.original.push(QueueItem { uid, track });
            self.uid_index.insert(uid, idx);
        }
        self.shuffled_uids = None;
        self.current_pos = start_index.filter(|idx| *idx < self.original.len());
        // An empty queue stays shuffled so the mode carries over to the next one.
        if was_shuffled {
            self.apply_shuffle(shuffle_seed);
        }
        self.bump_generation();
    }

    /// Restore a persisted snapshot keeping its visible order, `current_index`,
    /// `shuffled` state and `repeat` mode; a malformed `original_order` is ignored.
    pub fn restore_queue(
        &mut self,
        tracks: Vec<TrackId>,
        current_index: Option<usize>,
        shuffled: bool,
        original_order: &[usize],
        repeat: RepeatMode,
    ) {
        self.original.clear();
        self.uid_index.clear();
        let len = tracks.len();
        let uids: Vec<u64> = (0..len).map(|_| self.alloc_uid()).collect();
        let mut seen = vec![false; len];
        let is_permutation = shuffled
            && original_order.len() == len
            && original_order.iter().all(|idx| {
                seen.get_mut(*idx)
                    .is_some_and(|s| !std::mem::replace(s, true))
            });
        let order: Vec<usize> = if is_permutation {
            original_order.to_vec()
        } else {
            (0..len).collect()
        };
        let mut slots: Vec<Option<TrackId>> = tracks.into_iter().map(Some).collect();
        for visible in order {
            if let (Some(track), Some(uid)) = (
                slots.get_mut(visible).and_then(Option::take),
                uids.get(visible).copied(),
            ) {
                self.uid_index.insert(uid, self.original.len());
                self.original.push(QueueItem { uid, track });
            }
        }
        self.shuffled_uids = shuffled.then_some(uids);
        self.current_pos = current_index.filter(|idx| *idx < self.original.len());
        self.repeat = repeat;
        self.bump_generation();
    }

    /// Visible indices listed in original (unshuffled) order; empty when not shuffled.
    pub fn original_order(&self) -> Vec<usize> {
        let Some(uids) = &self.shuffled_uids else {
            return Vec::new();
        };
        let visible: HashMap<u64, usize> = uids.iter().enumerate().map(|(i, u)| (*u, i)).collect();
        let order = self
            .original
            .iter()
            .filter_map(|item| visible.get(&item.uid).copied());
        order.collect()
    }

    /// Enable or disable non-destructive shuffle.
    ///
    /// Enabling keeps the currently playing track at index `0` and shuffles the
    /// remaining tracks deterministically from `seed`. Disabling restores the
    /// original order while keeping the currently playing track active.
    pub fn set_shuffle(&mut self, enabled: bool, seed: u64) {
        match (enabled, self.shuffled_uids.is_some()) {
            (true, false) => {
                self.apply_shuffle(seed);
                self.bump_generation();
            }
            (false, true) => {
                let active_uid = self.current_uid();
                self.shuffled_uids = None;
                self.current_pos = active_uid.and_then(|uid| self.uid_index.get(&uid).copied());
                self.bump_generation();
            }
            _ => {}
        }
    }

    /// Insert `track` immediately after the active track (or at index `0`).
    pub fn play_next(&mut self, track: TrackId) {
        let uid = self.alloc_uid();
        let insert_orig = self
            .current_uid()
            .and_then(|active| self.uid_index.get(&active).copied())
            .map_or(0, |pos| pos + 1)
            .min(self.original.len());
        self.original.insert(insert_orig, QueueItem { uid, track });
        self.rebuild_uid_index();

        if let Some(uids) = &mut self.shuffled_uids {
            let insert_vis = self.current_pos.map_or(0, |pos| pos + 1).min(uids.len());
            uids.insert(insert_vis, uid);
        }
        self.bump_generation();
    }

    /// Append `track` to the end of the queue.
    pub fn add_to_queue(&mut self, track: TrackId) {
        let uid = self.alloc_uid();
        let idx = self.original.len();
        self.original.push(QueueItem { uid, track });
        self.uid_index.insert(uid, idx);
        if let Some(uids) = &mut self.shuffled_uids {
            uids.push(uid);
        }
        self.bump_generation();
    }

    /// Remove the track at visible index `index`, returning it when valid.
    pub fn remove_at(&mut self, index: usize) -> Option<TrackId> {
        let uid = self.uid_at(index)?;
        if let Some(uids) = &mut self.shuffled_uids {
            uids.remove(index);
        }
        let orig_pos = self.uid_index.get(&uid).copied()?;
        let removed = self.original.remove(orig_pos);
        self.rebuild_uid_index();

        if let Some(cur) = self.current_pos {
            if self.original.is_empty() {
                self.current_pos = None;
            } else if index < cur {
                self.current_pos = Some(cur - 1);
            } else if index == cur && cur >= self.original.len() {
                self.current_pos = Some(self.original.len() - 1);
            }
        }
        self.bump_generation();
        Some(removed.track)
    }

    /// Move a track from visible index `from` to `to`.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        let len = self.len();
        if from >= len || to >= len {
            return false;
        }
        if from == to {
            return true;
        }
        let active_uid = self.current_uid();
        if let Some(uids) = &mut self.shuffled_uids {
            let uid = uids.remove(from);
            uids.insert(to, uid);
            self.current_pos = active_uid.and_then(|id| uids.iter().position(|u| *u == id));
        } else {
            let item = self.original.remove(from);
            self.original.insert(to, item);
            self.rebuild_uid_index();
            self.current_pos = active_uid.and_then(|id| self.uid_index.get(&id).copied());
        }
        self.bump_generation();
        true
    }

    /// Advance to the next track. When `auto` is `true` and [`RepeatMode::One`]
    /// is active, returns the current track again.
    pub fn advance_next(&mut self, auto: bool) -> Option<TrackId> {
        let len = self.len();
        if len == 0 {
            self.current_pos = None;
            return None;
        }
        let next_pos = match self.current_pos {
            Some(cur) if auto && self.repeat == RepeatMode::One => Some(cur),
            Some(cur) if cur + 1 < len => Some(cur + 1),
            Some(_) if self.repeat == RepeatMode::All => Some(0),
            Some(_) => None,
            None => Some(0),
        };
        self.current_pos = next_pos;
        self.bump_generation();
        self.current_track().cloned()
    }

    /// Select the track at visible index `index`, bumping generation when valid.
    pub fn jump_to(&mut self, index: usize) -> Option<TrackId> {
        if index >= self.len() {
            return None;
        }
        self.current_pos = Some(index);
        self.bump_generation();
        self.current_track().cloned()
    }

    /// Step backward: restart the active track if `position_ms > 3000`, else
    /// move to the previous track (wrapping when [`RepeatMode::All`]).
    pub fn step_previous(&mut self, position_ms: u64) -> StepPrevious {
        let len = self.len();
        let Some(cur) = self.current_pos else {
            return StepPrevious::Empty;
        };
        let Some(current_track) = self.current_track().cloned() else {
            return StepPrevious::Empty;
        };
        if position_ms > PREVIOUS_RESTART_THRESHOLD_MS {
            self.bump_generation();
            return StepPrevious::RestartTrack(current_track);
        }
        if cur > 0 {
            self.current_pos = Some(cur - 1);
            self.bump_generation();
            return self
                .current_track()
                .cloned()
                .map_or(StepPrevious::Empty, StepPrevious::Changed);
        }
        if self.repeat == RepeatMode::All && len > 1 {
            self.current_pos = Some(len - 1);
            self.bump_generation();
            return self
                .current_track()
                .cloned()
                .map_or(StepPrevious::Empty, StepPrevious::Changed);
        }
        self.bump_generation();
        StepPrevious::RestartTrack(current_track)
    }

    fn apply_shuffle(&mut self, seed: u64) {
        let active_uid = self.current_uid();
        let mut pool: Vec<u64> = self
            .original
            .iter()
            .map(|item| item.uid)
            .filter(|uid| Some(*uid) != active_uid)
            .collect();
        fisher_yates(&mut pool, seed);

        let mut order = Vec::with_capacity(self.original.len());
        if let Some(active) = active_uid {
            order.push(active);
            self.current_pos = Some(0);
        }
        order.extend(pool);
        self.shuffled_uids = Some(order);
    }

    fn current_uid(&self) -> Option<u64> {
        self.current_pos.and_then(|pos| self.uid_at(pos))
    }

    fn uid_at(&self, index: usize) -> Option<u64> {
        match &self.shuffled_uids {
            Some(uids) => uids.get(index).copied(),
            None => self.original.get(index).map(|item| item.uid),
        }
    }

    fn track_by_uid(&self, uid: u64) -> Option<&TrackId> {
        let idx = *self.uid_index.get(&uid)?;
        self.original.get(idx).map(|item| &item.track)
    }

    fn rebuild_uid_index(&mut self) {
        self.uid_index.clear();
        for (idx, item) in self.original.iter().enumerate() {
            self.uid_index.insert(item.uid, idx);
        }
    }

    fn alloc_uid(&mut self) -> u64 {
        let uid = self.next_uid;
        self.next_uid = self.next_uid.wrapping_add(1).max(1);
        uid
    }

    fn bump_generation(&mut self) {
        self.generation_id = self.generation_id.saturating_add(1);
    }
}
