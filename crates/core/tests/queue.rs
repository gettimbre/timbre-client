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
