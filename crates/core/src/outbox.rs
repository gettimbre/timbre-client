//! Conflict-safe offline mutation outbox with coalescing, idempotent scrobble
//! keys, optimistic playlist concurrency tokens, and dead-letter isolation.

use std::collections::VecDeque;
use timbre_client_kernel::{PlaylistId, TrackId};

/// Maximum length of a Timbre `/api/v1/activity/scrobble` `op_id`.
pub const MAX_OP_ID_LEN: usize = 64;

/// Catalog entity kind targeted by favorite or rating mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutboxTargetKind {
    /// Track target.
    Track,
    /// Album target.
    Album,
    /// Artist target.
    Artist,
}

/// Offline mutation payload queued for replay once connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxOpKind {
    /// Star or unstar a track, album, or artist.
    SetFavorite {
        /// Entity kind.
        kind: OutboxTargetKind,
        /// Target opaque id.
        id: String,
        /// Desired starred state.
        starred: bool,
    },
    /// Set (`Some(1..=5)`) or clear (`None`) a user rating.
    SetRating {
        /// Entity kind.
        kind: OutboxTargetKind,
        /// Target opaque id.
        id: String,
        /// Rating value (`1..=5`), or `None` to clear.
        rating: Option<u8>,
    },
    /// Completed playback scrobble carrying a unique printable ASCII `op_id`.
    Scrobble {
        /// Played track id.
        track_id: TrackId,
        /// Completion timestamp in Unix milliseconds.
        played_at_ms: u64,
        /// Client-generated idempotency key (`1..=64` printable ASCII).
        op_id: String,
    },
    /// Optimistically guarded playlist mutation.
    UpdatePlaylist {
        /// Target playlist id.
        playlist_id: PlaylistId,
        /// Expected server `updated_at_ms` token (`409 playlists.conflict` on mismatch).
        expected_updated_at_ms: Option<u64>,
        /// Full replacement track list (mutually exclusive with add/remove).
        replace_track_ids: Option<Vec<TrackId>>,
        /// Tracks to append.
        add_track_ids: Option<Vec<TrackId>>,
        /// Entry indices to remove before appending.
        remove_indices: Option<Vec<usize>>,
    },
}

/// One queued offline mutation with retry metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxOp {
    /// Monotonic local sequence number.
    pub seq: u64,
    /// Mutation payload.
    pub kind: OutboxOpKind,
    /// Number of failed delivery attempts so far.
    pub attempts: u32,
}

/// Permanently rejected mutation moved out of the head-of-line queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadLetterEntry {
    /// Original operation that could not be applied remotely.
    pub op: OutboxOp,
    /// Human-readable rejection reason (for logs or diagnostics).
    pub reason: String,
}

/// Result of attempting to deliver the head operation to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// Operation was accepted by the server.
    Delivered,
    /// Remote entity no longer exists (HTTP `404`): dead-letter without blocking.
    NotFound {
        /// Diagnostic detail.
        reason: String,
    },
    /// Playlist concurrency conflict (HTTP `409`): dead-letter so later ops proceed.
    Conflict {
        /// Diagnostic detail.
        reason: String,
    },
    /// Transient transport/server error (`5xx`/timeout): keep queued for retry.
    Retryable {
        /// Diagnostic detail.
        reason: String,
    },
}

/// Returns `true` when `op_id` satisfies Timbre's `1..=64` printable ASCII rule.
pub fn is_valid_op_id(op_id: &str) -> bool {
    !op_id.is_empty()
        && op_id.len() <= MAX_OP_ID_LEN
        && op_id.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// Offline mutation outbox preserving order while preventing head-of-line stalls.
#[derive(Clone, Debug)]
pub struct OutboxQueue {
    device_tag: String,
    next_seq: u64,
    pending: VecDeque<OutboxOp>,
    dead_letter: Vec<DeadLetterEntry>,
}

impl OutboxQueue {
    /// Create a new outbox scoped to `device_tag` (sanitized to printable ASCII).
    pub fn new(device_tag: &str) -> Self {
        let sanitized: String = device_tag
            .bytes()
            .filter(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            .take(24)
            .map(char::from)
            .collect();
        let tag = if sanitized.is_empty() {
            "client".to_owned()
        } else {
            sanitized
        };
        Self {
            device_tag: tag,
            next_seq: 1,
            pending: VecDeque::new(),
            dead_letter: Vec::new(),
        }
    }

    /// Number of pending operations awaiting delivery.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Peek at the next pending operation.
    pub fn peek(&self) -> Option<&OutboxOp> {
        self.pending.front()
    }

    /// Borrow dead-lettered operations removed after `404` or `409`.
    pub fn dead_letters(&self) -> &[DeadLetterEntry] {
        &self.dead_letter
    }

    /// Enqueue or coalesce a favorite toggle for `(kind, id)`.
    pub fn enqueue_favorite(
        &mut self,
        kind: OutboxTargetKind,
        id: impl Into<String>,
        starred: bool,
    ) -> u64 {
        let id = id.into();
        for op in &mut self.pending {
            if let OutboxOpKind::SetFavorite {
                kind: existing_kind,
                id: existing_id,
                starred: existing_starred,
            } = &mut op.kind
                && *existing_kind == kind
                && *existing_id == id
            {
                *existing_starred = starred;
                return op.seq;
            }
        }
        self.push_op(OutboxOpKind::SetFavorite { kind, id, starred })
    }

    /// Enqueue or coalesce a rating update for `(kind, id)`.
    pub fn enqueue_rating(
        &mut self,
        kind: OutboxTargetKind,
        id: impl Into<String>,
        rating: Option<u8>,
    ) -> u64 {
        let id = id.into();
        let clamped = rating.map(|v| v.clamp(1, 5));
        for op in &mut self.pending {
            if let OutboxOpKind::SetRating {
                kind: existing_kind,
                id: existing_id,
                rating: existing_rating,
            } = &mut op.kind
                && *existing_kind == kind
                && *existing_id == id
            {
                *existing_rating = clamped;
                return op.seq;
            }
        }
        self.push_op(OutboxOpKind::SetRating {
            kind,
            id,
            rating: clamped,
        })
    }

    /// Enqueue an idempotent scrobble with a deterministic unique `op_id`.
    pub fn enqueue_scrobble(&mut self, track_id: TrackId, played_at_ms: u64) -> (u64, String) {
        let seq = self.next_seq;
        let op_id = format!("scb-{}-{seq:016x}", self.device_tag);
        let assigned = self.push_op(OutboxOpKind::Scrobble {
            track_id,
            played_at_ms,
            op_id: op_id.clone(),
        });
        (assigned, op_id)
    }

    /// Enqueue a playlist mutation carrying its `expected_updated_at_ms` token.
    pub fn enqueue_playlist_update(
        &mut self,
        playlist_id: PlaylistId,
        expected_updated_at_ms: Option<u64>,
        replace_track_ids: Option<Vec<TrackId>>,
        add_track_ids: Option<Vec<TrackId>>,
        remove_indices: Option<Vec<usize>>,
    ) -> u64 {
        self.push_op(OutboxOpKind::UpdatePlaylist {
            playlist_id,
            expected_updated_at_ms,
            replace_track_ids,
            add_track_ids,
            remove_indices,
        })
    }

    /// Apply the delivery outcome for operation `seq`.
    ///
    /// Returns `Some(DeadLetterEntry)` when a `404` or `409` moved the operation
    /// into the dead-letter buffer so subsequent queued ops remain unblocked.
    pub fn record_outcome(
        &mut self,
        seq: u64,
        outcome: DeliveryOutcome,
    ) -> Option<DeadLetterEntry> {
        let pos = self.pending.iter().position(|op| op.seq == seq)?;
        match outcome {
            DeliveryOutcome::Delivered => {
                self.pending.remove(pos);
                None
            }
            DeliveryOutcome::NotFound { reason } | DeliveryOutcome::Conflict { reason } => {
                let op = self.pending.remove(pos)?;
                let entry = DeadLetterEntry { op, reason };
                self.dead_letter.push(entry.clone());
                Some(entry)
            }
            DeliveryOutcome::Retryable { .. } => {
                if let Some(op) = self.pending.get_mut(pos) {
                    op.attempts = op.attempts.saturating_add(1);
                }
                None
            }
        }
    }

    fn push_op(&mut self, kind: OutboxOpKind) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.pending.push_back(OutboxOp {
            seq,
            kind,
            attempts: 0,
        });
        seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_favorites_and_ratings_and_generates_valid_scrobble_op_ids() {
        let mut outbox = OutboxQueue::new("desk win/1");
        let s1 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
        let s2 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", false);
        assert_eq!(s1, s2);
        assert_eq!(outbox.pending_len(), 1);

        let r1 = outbox.enqueue_rating(OutboxTargetKind::Album, "al-1", Some(3));
        let r2 = outbox.enqueue_rating(OutboxTargetKind::Album, "al-1", Some(5));
        assert_eq!(r1, r2);
        assert_eq!(outbox.pending_len(), 2);

        let (_, op_a) = outbox.enqueue_scrobble(TrackId::new("tr-1").unwrap(), 1_000);
        let (_, op_b) = outbox.enqueue_scrobble(TrackId::new("tr-1").unwrap(), 2_000);
        assert_ne!(op_a, op_b);
        assert!(is_valid_op_id(&op_a));
        assert!(is_valid_op_id(&op_b));
    }

    #[test]
    fn dead_letters_404_without_blocking_later_operations() {
        let mut outbox = OutboxQueue::new("laptop");
        let missing = outbox.enqueue_favorite(OutboxTargetKind::Track, "deleted-tr", true);
        let valid = outbox.enqueue_playlist_update(
            PlaylistId::new("pl-1").unwrap(),
            Some(123_456),
            None,
            Some(vec![TrackId::new("tr-9").unwrap()]),
            None,
        );

        let dead = outbox
            .record_outcome(
                missing,
                DeliveryOutcome::NotFound {
                    reason: "track deleted on server".to_owned(),
                },
            )
            .expect("must return dead-letter entry");
        assert_eq!(dead.op.seq, missing);
        assert_eq!(outbox.dead_letters().len(), 1);
        assert_eq!(outbox.peek().map(|op| op.seq), Some(valid));
    }
}
