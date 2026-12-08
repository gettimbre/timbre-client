//! Conflict-safe offline mutation outbox with non-in-flight coalescing,
//! restart-safe idempotent scrobble keys, optimistic playlist concurrency
//! tokens, persistence restore, and dead-letter isolation.

use std::collections::VecDeque;
pub use timbre_client_kernel::{
    DeadLetterEntry, OutboxOp, OutboxOpKind, OutboxSnapshot, OutboxTargetKind,
};
use timbre_client_kernel::{PlaylistId, TrackId};

/// Maximum length of a Timbre `/api/v1/activity/scrobble` `op_id`.
pub const MAX_OP_ID_LEN: usize = 64;
/// Maximum transient retry attempts before an outbox op is dead-lettered.
pub const MAX_RETRY_ATTEMPTS: u32 = 8;
const MAX_DEVICE_TAG_LEN: usize = 20;
const MAX_DEAD_LETTERS: usize = 200;

/// Result of attempting to deliver an operation to the server.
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
    /// Non-retryable client rejection (e.g. HTTP `400`/`403`/`422`): dead-letter immediately.
    Rejected {
        /// Diagnostic detail.
        reason: String,
    },
    /// Delivery deferred due to auth revocation or offline state (does not consume retries).
    Deferred {
        /// Diagnostic detail.
        reason: String,
    },
    /// Transient transport/server error (`5xx`/timeout): keep queued for retry up to cap.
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

fn sanitize_device_tag(device_tag: &str) -> String {
    let sanitized: String = device_tag
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        .take(MAX_DEVICE_TAG_LEN)
        .map(char::from)
        .collect();
    if sanitized.is_empty() {
        "client".to_owned()
    } else {
        sanitized
    }
}

/// Offline mutation outbox preserving order, preventing head-of-line stalls,
/// and protecting in-flight requests from destructive in-place coalescing.
#[derive(Clone, Debug)]
pub struct OutboxQueue {
    device_tag: String,
    session_nonce: u64,
    next_seq: u64,
    in_flight_seq: Option<u64>,
    pending: VecDeque<OutboxOp>,
    dead_letter: Vec<DeadLetterEntry>,
}

impl OutboxQueue {
    /// Create a fresh outbox scoped to `device_tag` and a per-session
    /// `session_nonce` (e.g. startup epoch nanos or OS entropy) so scrobble
    /// `op_id`s never collide across client restarts.
    pub fn new(device_tag: &str, session_nonce: u64) -> Self {
        Self {
            device_tag: sanitize_device_tag(device_tag),
            session_nonce,
            next_seq: 1,
            in_flight_seq: None,
            pending: VecDeque::new(),
            dead_letter: Vec::new(),
        }
    }

    /// Restore a persisted outbox from local storage, advancing `next_seq` past
    /// any restored sequence numbers so new operations never collide.
    pub fn restore(
        device_tag: &str,
        session_nonce: u64,
        next_seq: u64,
        pending: Vec<OutboxOp>,
        dead_letter: Vec<DeadLetterEntry>,
    ) -> Self {
        let max_seen = pending
            .iter()
            .map(|op| op.seq)
            .chain(dead_letter.iter().map(|entry| entry.op.seq))
            .max()
            .unwrap_or(0);
        let safe_next = next_seq.max(max_seen.saturating_add(1)).max(1);
        Self {
            device_tag: sanitize_device_tag(device_tag),
            session_nonce,
            next_seq: safe_next,
            in_flight_seq: None,
            pending: VecDeque::from(pending),
            dead_letter,
        }
    }

    /// Restore an outbox directly from a persisted [`OutboxSnapshot`].
    pub fn from_snapshot(device_tag: &str, session_nonce: u64, snapshot: OutboxSnapshot) -> Self {
        Self::restore(
            device_tag,
            session_nonce,
            snapshot.next_seq,
            snapshot.pending,
            snapshot.dead_letter,
        )
    }

    /// Capture a persistence snapshot of this outbox.
    pub fn snapshot(&self) -> OutboxSnapshot {
        OutboxSnapshot {
            next_seq: self.next_seq,
            pending: self.pending_ops(),
            dead_letter: self.dead_letter.clone(),
        }
    }

    /// Per-session nonce embedded in generated scrobble `op_id`s.
    pub const fn session_nonce(&self) -> u64 {
        self.session_nonce
    }

    /// Next sequence number to be assigned on enqueue (for storage snapshots).
    pub const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Sequence number of the currently in-flight operation, if any.
    pub const fn in_flight_seq(&self) -> Option<u64> {
        self.in_flight_seq
    }

    /// Number of pending operations awaiting delivery.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Snapshot all pending operations in FIFO order (for persistence).
    pub fn pending_ops(&self) -> Vec<OutboxOp> {
        self.pending.iter().cloned().collect()
    }

    /// Peek at the next pending operation.
    pub fn peek(&self) -> Option<&OutboxOp> {
        self.pending.front()
    }

    /// Mark `seq` as currently in-flight on the network so newer toggles for
    /// the same entity enqueue behind it instead of mutating it in place.
    pub fn mark_in_flight(&mut self, seq: u64) -> bool {
        if self.pending.iter().any(|op| op.seq == seq) {
            self.in_flight_seq = Some(seq);
            true
        } else {
            false
        }
    }

    /// Claim the head pending operation for delivery if none is in flight.
    pub fn take_next_for_delivery(&mut self) -> Option<OutboxOp> {
        if self.in_flight_seq.is_some() {
            return None;
        }
        let op = self.pending.front()?.clone();
        self.in_flight_seq = Some(op.seq);
        Some(op)
    }

    /// Borrow dead-lettered operations removed after `404` or `409`.
    pub fn dead_letters(&self) -> &[DeadLetterEntry] {
        &self.dead_letter
    }

    /// Enqueue or coalesce a favorite toggle for `(kind, id)`.
    ///
    /// Inspects pending operations from newest to oldest so a retryable older
    /// op never gets overwritten ahead of a newer opposite toggle, and never
    /// mutates an in-flight operation.
    pub fn enqueue_favorite(
        &mut self,
        kind: OutboxTargetKind,
        id: impl Into<String>,
        starred: bool,
    ) -> u64 {
        let id = id.into();
        for op in self.pending.iter_mut().rev() {
            if let OutboxOpKind::SetFavorite {
                kind: existing_kind,
                id: existing_id,
                starred: existing_starred,
            } = &mut op.kind
                && *existing_kind == kind
                && *existing_id == id
            {
                if Some(op.seq) == self.in_flight_seq {
                    break;
                }
                *existing_starred = starred;
                return op.seq;
            }
        }
        self.push_op(OutboxOpKind::SetFavorite { kind, id, starred })
    }

    /// Enqueue or coalesce a rating update for `(kind, id)` from newest to
    /// oldest without mutating an in-flight operation.
    pub fn enqueue_rating(
        &mut self,
        kind: OutboxTargetKind,
        id: impl Into<String>,
        rating: Option<u8>,
    ) -> u64 {
        let id = id.into();
        let clamped = rating.map(|v| v.clamp(1, 5));
        for op in self.pending.iter_mut().rev() {
            if let OutboxOpKind::SetRating {
                kind: existing_kind,
                id: existing_id,
                rating: existing_rating,
            } = &mut op.kind
                && *existing_kind == kind
                && *existing_id == id
            {
                if Some(op.seq) == self.in_flight_seq {
                    break;
                }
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

    /// Enqueue an idempotent scrobble with a session-scoped unique `op_id`.
    pub fn enqueue_scrobble(&mut self, track_id: TrackId, played_at_ms: u64) -> (u64, String) {
        let seq = self.next_seq;
        let op_id = format!(
            "scb-{}-{:016x}-{seq:08x}",
            self.device_tag, self.session_nonce
        );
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

    /// Merge pending operations queued on an earlier session (for example while
    /// a reconnect was in progress), skipping sequences already present or older
    /// than `min_seq_exclusive`.
    pub fn merge_pending(&mut self, extra: &[OutboxOp], min_seq_exclusive: u64) -> usize {
        let mut added = 0usize;
        for op in extra {
            if op.seq <= min_seq_exclusive
                || self.pending.iter().any(|existing| existing.seq == op.seq)
            {
                continue;
            }
            let seq = self.next_seq.max(op.seq);
            self.next_seq = seq.saturating_add(1);
            self.pending.push_back(OutboxOp {
                seq,
                kind: op.kind.clone(),
                attempts: op.attempts,
            });
            added += 1;
        }
        added
    }

    /// Apply the delivery outcome for operation `seq`, clearing `in_flight_seq`
    /// when it matches and returning `Some(DeadLetterEntry)` on permanent failure
    /// or retry exhaustion.
    pub fn record_outcome(
        &mut self,
        seq: u64,
        outcome: DeliveryOutcome,
    ) -> Option<DeadLetterEntry> {
        if self.in_flight_seq == Some(seq) {
            self.in_flight_seq = None;
        }
        let pos = self.pending.iter().position(|op| op.seq == seq)?;
        match outcome {
            DeliveryOutcome::Delivered => {
                self.pending.remove(pos);
                None
            }
            DeliveryOutcome::NotFound { reason }
            | DeliveryOutcome::Conflict { reason }
            | DeliveryOutcome::Rejected { reason } => {
                let op = self.pending.remove(pos)?;
                Some(self.push_dead_letter(op, reason))
            }
            DeliveryOutcome::Deferred { .. } => None,
            DeliveryOutcome::Retryable { reason } => {
                let exhausted = if let Some(op) = self.pending.get_mut(pos) {
                    op.attempts = op.attempts.saturating_add(1);
                    op.attempts >= MAX_RETRY_ATTEMPTS
                } else {
                    false
                };
                if exhausted {
                    let op = self.pending.remove(pos)?;
                    Some(self.push_dead_letter(op, reason))
                } else {
                    None
                }
            }
        }
    }

    fn push_dead_letter(&mut self, op: OutboxOp, reason: String) -> DeadLetterEntry {
        let entry = DeadLetterEntry { op, reason };
        self.dead_letter.push(entry.clone());
        if self.dead_letter.len() > MAX_DEAD_LETTERS {
            let excess = self.dead_letter.len() - MAX_DEAD_LETTERS;
            self.dead_letter.drain(..excess);
        }
        entry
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
