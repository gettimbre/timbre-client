//! Behavioral tests for `timbre_client_core::OutboxQueue`.

use timbre_client_core::{
    DeliveryOutcome, OutboxOpKind, OutboxQueue, OutboxTargetKind, is_valid_op_id,
};
use timbre_client_kernel::{PlaylistId, TrackId};

#[test]
fn coalesces_queued_ops_and_generates_session_unique_valid_scrobble_op_ids() {
    let mut outbox_a = OutboxQueue::new("desk win/1 with very long name", 0x1111_2222_3333_4444);
    let mut outbox_b = OutboxQueue::new("desk win/1 with very long name", 0x9999_aaaa_bbbb_cccc);

    let s1 = outbox_a.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
    let s2 = outbox_a.enqueue_favorite(OutboxTargetKind::Track, "tr-1", false);
    assert_eq!(s1, s2);
    assert_eq!(outbox_a.pending_len(), 1);

    let r1 = outbox_a.enqueue_rating(OutboxTargetKind::Album, "al-1", Some(3));
    let r2 = outbox_a.enqueue_rating(OutboxTargetKind::Album, "al-1", Some(5));
    assert_eq!(r1, r2);
    assert_eq!(outbox_a.pending_len(), 2);

    let tr = TrackId::new("tr-1").unwrap();
    let (_, first_a) = outbox_a.enqueue_scrobble(tr.clone(), 1_000);
    let (_, second_a) = outbox_a.enqueue_scrobble(tr.clone(), 2_000);
    let (_, first_b) = outbox_b.enqueue_scrobble(tr, 1_000);
    assert_ne!(first_a, second_a);
    assert_ne!(first_a, first_b);
    assert!(is_valid_op_id(&first_a));
    assert!(is_valid_op_id(&second_a));
    assert!(is_valid_op_id(&first_b));
}

#[test]
fn in_flight_favorite_and_rating_are_never_mutated_by_newer_user_toggles() {
    let mut outbox = OutboxQueue::new("desktop", 42);
    let seq1 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-9", true);
    assert!(outbox.mark_in_flight(seq1));
    assert_eq!(outbox.in_flight_seq(), Some(seq1));

    let seq2 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-9", false);
    assert_ne!(seq1, seq2);
    assert_eq!(outbox.pending_len(), 2);

    // A third toggle while seq1 is still in flight coalesces into seq2 (not seq1).
    let seq3 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-9", true);
    assert_eq!(seq3, seq2);
    let seq4 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-9", false);
    assert_eq!(seq4, seq2);

    outbox.record_outcome(seq1, DeliveryOutcome::Delivered);
    assert_eq!(outbox.in_flight_seq(), None);
    assert_eq!(outbox.pending_len(), 1);
    let remaining = outbox.take_next_for_delivery().unwrap();
    assert_eq!(remaining.seq, seq2);
    assert_eq!(
        remaining.kind,
        OutboxOpKind::SetFavorite {
            kind: OutboxTargetKind::Track,
            id: "tr-9".to_owned(),
            starred: false,
        }
    );
    outbox.record_outcome(seq2, DeliveryOutcome::Delivered);

    let r1 = outbox.enqueue_rating(OutboxTargetKind::Album, "al-2", Some(4));
    assert!(outbox.mark_in_flight(r1));
    let r2 = outbox.enqueue_rating(OutboxTargetKind::Album, "al-2", None);
    assert_ne!(r1, r2);
    outbox.record_outcome(r1, DeliveryOutcome::Delivered);
    assert_eq!(outbox.peek().map(|op| op.seq), Some(r2));
}

#[test]
fn restore_preserves_next_seq_pending_and_dead_letters_across_restarts() {
    let mut initial = OutboxQueue::new("laptop", 0xaa01);
    let missing = initial.enqueue_favorite(OutboxTargetKind::Track, "deleted-tr", true);
    let valid = initial.enqueue_playlist_update(
        PlaylistId::new("pl-1").unwrap(),
        Some(123_456),
        None,
        Some(vec![TrackId::new("tr-9").unwrap()]),
        None,
    );
    let dead = initial
        .record_outcome(
            missing,
            DeliveryOutcome::NotFound {
                reason: "track deleted on server".to_owned(),
            },
        )
        .expect("must return dead-letter entry");
    assert_eq!(dead.op.seq, missing);

    let mut restored = OutboxQueue::restore(
        "laptop",
        0xbb02,
        initial.next_seq(),
        initial.pending_ops(),
        initial.dead_letters().to_vec(),
    );
    assert_eq!(restored.dead_letters().len(), 1);
    assert_eq!(restored.peek().map(|op| op.seq), Some(valid));
    let (next_assigned, next_op_id) =
        restored.enqueue_scrobble(TrackId::new("tr-10").unwrap(), 9_000);
    assert!(next_assigned > valid);
    assert!(is_valid_op_id(&next_op_id));
}

#[test]
fn coalescing_updates_newest_entry_and_retry_cap_unblocks_head_of_line() {
    let mut outbox = OutboxQueue::new("desktop", 77);
    let seq1 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
    assert!(outbox.mark_in_flight(seq1));
    let seq2 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", false);
    assert_ne!(seq1, seq2);

    // seq1 fails retryably, then user stars again -> must update seq2 (newest), not seq1.
    assert!(
        outbox
            .record_outcome(
                seq1,
                DeliveryOutcome::Retryable {
                    reason: "timeout".to_owned(),
                },
            )
            .is_none()
    );
    let seq3 = outbox.enqueue_favorite(OutboxTargetKind::Track, "tr-1", true);
    assert_eq!(seq3, seq2);
    let ops = outbox.pending_ops();
    assert_eq!(ops.len(), 2);
    assert_eq!(
        ops[1].kind,
        OutboxOpKind::SetFavorite {
            kind: OutboxTargetKind::Track,
            id: "tr-1".to_owned(),
            starred: true,
        }
    );

    // Deferred does not burn attempts; Rejected dead-letters immediately; Retryable caps at 8.
    assert!(
        outbox
            .record_outcome(
                seq1,
                DeliveryOutcome::Deferred {
                    reason: "offline".to_owned(),
                },
            )
            .is_none()
    );
    assert_eq!(outbox.peek().unwrap().attempts, 1);
    for _ in 1..7 {
        assert!(
            outbox
                .record_outcome(
                    seq1,
                    DeliveryOutcome::Retryable {
                        reason: "500".to_owned(),
                    },
                )
                .is_none()
        );
    }
    let dead = outbox
        .record_outcome(
            seq1,
            DeliveryOutcome::Retryable {
                reason: "500".to_owned(),
            },
        )
        .expect("8th retry dead-letters head op");
    assert_eq!(dead.op.seq, seq1);
    assert_eq!(outbox.peek().map(|op| op.seq), Some(seq2));
    assert!(
        outbox
            .record_outcome(
                seq2,
                DeliveryOutcome::Rejected {
                    reason: "400".to_owned(),
                },
            )
            .is_some()
    );
    assert_eq!(outbox.pending_len(), 0);
}
