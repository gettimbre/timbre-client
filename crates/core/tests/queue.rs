//! Behavioral tests for `timbre_client_core::QueueEngine`.

use timbre_client_core::{QueueEngine, RepeatMode, StepPrevious};
use timbre_client_kernel::TrackId;

fn tracks(names: &[&str]) -> Vec<TrackId> {
    names.iter().filter_map(|n| TrackId::new(*n).ok()).collect()
}

#[test]
fn non_destructive_shuffle_keeps_active_first_and_restores_original_order() {
    let mut q = QueueEngine::new();
    let initial = tracks(&["t1", "t2", "t3", "t4", "t5", "t6"]);
    q.set_queue(initial.clone(), Some(2), 99);
    assert_eq!(q.current_track().map(TrackId::as_str), Some("t3"));
    let g1 = q.generation_id();

    q.set_shuffle(true, 42);
    assert!(q.is_shuffled());
    assert!(q.generation_id() > g1);
    assert_eq!(q.current_index(), Some(0));
    assert_eq!(q.current_track().map(TrackId::as_str), Some("t3"));
    assert_eq!(q.visible_tracks()[0].as_str(), "t3");
    assert_ne!(q.visible_tracks(), initial);

    q.set_shuffle(false, 42);
    assert!(!q.is_shuffled());
    assert_eq!(q.visible_tracks(), initial);
    assert_eq!(q.current_index(), Some(2));
    assert_eq!(q.current_track().map(TrackId::as_str), Some("t3"));
}

#[test]
fn repeat_modes_and_step_previous_behave_accurately() {
    let mut q = QueueEngine::new();
    q.set_queue(tracks(&["a", "b"]), Some(0), 1);

    q.set_repeat_mode(RepeatMode::One);
    assert_eq!(
        q.advance_next(true).as_ref().map(TrackId::as_str),
        Some("a")
    );
    assert_eq!(
        q.advance_next(false).as_ref().map(TrackId::as_str),
        Some("b")
    );

    assert_eq!(
        q.step_previous(4_500),
        StepPrevious::RestartTrack(TrackId::new("b").unwrap())
    );
    assert_eq!(
        q.step_previous(1_500),
        StepPrevious::Changed(TrackId::new("a").unwrap())
    );

    q.set_repeat_mode(RepeatMode::All);
    assert_eq!(
        q.step_previous(0),
        StepPrevious::Changed(TrackId::new("b").unwrap())
    );
    assert_eq!(
        q.advance_next(true).as_ref().map(TrackId::as_str),
        Some("a")
    );

    q.set_repeat_mode(RepeatMode::Off);
    assert_eq!(
        q.advance_next(true).as_ref().map(TrackId::as_str),
        Some("b")
    );
    assert_eq!(q.advance_next(true), None);
}

#[test]
fn play_next_move_and_remove_preserve_active_track_and_bump_generation() {
    let mut q = QueueEngine::new();
    q.set_queue(tracks(&["a", "b", "c"]), Some(0), 7);
    let g0 = q.generation_id();

    q.play_next(TrackId::new("x").unwrap());
    assert_eq!(q.visible_tracks(), tracks(&["a", "x", "b", "c"]));
    assert!(q.generation_id() > g0);

    let g1 = q.generation_id();
    assert!(q.move_item(0, 2));
    assert_eq!(q.visible_tracks(), tracks(&["x", "b", "a", "c"]));
    assert_eq!(q.current_index(), Some(2));
    assert_eq!(q.current_track().map(TrackId::as_str), Some("a"));
    assert!(q.generation_id() > g1);

    assert_eq!(q.remove_at(0), Some(TrackId::new("x").unwrap()));
    assert_eq!(q.current_index(), Some(1));
    assert_eq!(q.current_track().map(TrackId::as_str), Some("a"));
}

#[test]
fn shuffled_queue_mutations_keep_uid_lookup_and_unshuffle_exact() {
    let mut q = QueueEngine::new();
    q.set_queue(tracks(&["t1", "t2", "t3", "t4", "t5"]), Some(1), 17);
    q.set_shuffle(true, 17);
    assert_eq!(q.current_track().map(TrackId::as_str), Some("t2"));

    q.play_next(TrackId::new("next").unwrap());
    let after_play_next = q.visible_tracks();
    assert_eq!(after_play_next.len(), 6);
    assert_eq!(after_play_next[0].as_str(), "t2");
    assert_eq!(after_play_next[1].as_str(), "next");

    assert!(q.move_item(1, 4));
    let after_move = q.visible_tracks();
    assert_eq!(after_move[0].as_str(), "t2");
    assert_eq!(after_move[4].as_str(), "next");

    let removed = q.remove_at(2);
    assert!(removed.is_some());
    let after_remove = q.visible_tracks();
    assert_eq!(after_remove.len(), 5);
    assert_eq!(after_remove[0].as_str(), "t2");
    assert!(after_remove.iter().any(|id| id.as_str() == "next"));
    if let Some(rm) = removed {
        assert!(!after_remove.contains(&rm));
    }

    q.set_shuffle(false, 17);
    let restored = q.visible_tracks();
    assert_eq!(restored.len(), 5);
    assert_eq!(q.current_track().map(TrackId::as_str), Some("t2"));
    assert!(restored.iter().any(|id| id.as_str() == "next"));
}

#[test]
fn clearing_the_queue_keeps_shuffle_mode_for_the_next_queue() {
    let mut q = QueueEngine::new();
    q.set_queue(tracks(&["t1", "t2", "t3"]), Some(0), 7);
    q.set_shuffle(true, 7);

    q.set_queue(Vec::new(), None, 1);
    assert!(q.is_shuffled());

    let album = tracks(&["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8"]);
    q.set_queue(album.clone(), Some(3), 11);
    assert!(q.is_shuffled());
    assert_eq!(q.current_track().map(TrackId::as_str), Some("a4"));
    assert_ne!(q.visible_tracks(), album);
}

#[test]
fn unshuffle_after_session_restore_returns_the_original_order() {
    use timbre_client_core::{PlaybackSession, RightTab};
    use timbre_client_kernel::ThemeMode;

    let album = tracks(&["t1", "t2", "t3", "t4", "t5", "t6"]);
    let mut session = PlaybackSession::new();
    session.queue_mut().set_queue(album.clone(), Some(2), 5);
    session.queue_mut().set_shuffle(true, 1_337);
    assert_ne!(session.queue().visible_tracks(), album);

    let snap =
        session.snapshot_session(None, 0, ThemeMode::Mono, true, false, RightTab::Queue, None);
    let mut restored = PlaybackSession::new();
    restored.restore_session(&snap, 1);
    assert_eq!(restored.queue().visible_tracks(), snap.queue);

    restored.queue_mut().set_shuffle(false, 1);
    assert_eq!(restored.queue().visible_tracks(), album);
    assert_eq!(
        restored.queue().current_track().map(TrackId::as_str),
        Some("t3")
    );
}
