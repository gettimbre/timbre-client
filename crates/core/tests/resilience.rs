//! Retry and auto-skip state machine.

use timbre_client_core::{FailureStage, PlaybackResilience, ResilienceStep};
use timbre_client_kernel::TrackId;

fn id(raw: &str) -> TrackId {
    let Ok(id) = TrackId::new(raw) else {
        unreachable!("valid track id");
    };
    id
}

#[test]
fn a_broken_stream_reconnects_twice_then_gives_up() {
    let mut state = PlaybackResilience::default();
    let track = id("a");
    for want in 1..=2 {
        let step = state.on_failure(&track, FailureStage::MidTrack, true);
        assert!(
            matches!(step, ResilienceStep::Reconnect { attempt, .. } if attempt == want),
            "{step:?}"
        );
    }
    assert_eq!(
        state.on_failure(&track, FailureStage::MidTrack, true),
        ResilienceStep::GiveUp
    );
}

#[test]
fn a_reconnect_that_cannot_open_uses_the_same_budget() {
    let mut state = PlaybackResilience::default();
    let track = id("a");
    let _ = state.on_failure(&track, FailureStage::MidTrack, true);
    assert!(matches!(
        state.on_failure(&track, FailureStage::Start, true),
        ResilienceStep::Reconnect { attempt: 2, .. }
    ));
    assert_eq!(
        state.on_failure(&track, FailureStage::Start, true),
        ResilienceStep::GiveUp
    );
}

#[test]
fn healthy_playback_restores_the_reconnect_budget() {
    let mut state = PlaybackResilience::default();
    let track = id("a");
    let _ = state.on_failure(&track, FailureStage::MidTrack, true);
    state.on_progress(&track, 60_000);
    state.on_progress(&track, 65_000);
    assert!(matches!(
        state.on_failure(&track, FailureStage::MidTrack, true),
        ResilienceStep::Reconnect { attempt: 2, .. }
    ));
    state.on_progress(&track, 65_000);
    state.on_progress(&track, 75_000);
    assert!(matches!(
        state.on_failure(&track, FailureStage::MidTrack, true),
        ResilienceStep::Reconnect { attempt: 1, .. }
    ));
}

#[test]
fn a_failed_start_retries_once_then_skips_when_something_follows() {
    let mut state = PlaybackResilience::default();
    let track = id("a");
    assert_eq!(
        state.on_failure(&track, FailureStage::Start, true),
        ResilienceStep::RetryStart { delay_ms: 400 }
    );
    assert_eq!(
        state.on_failure(&track, FailureStage::Start, true),
        ResilienceStep::SkipToNext { delay_ms: 1_200 }
    );

    let mut alone = PlaybackResilience::default();
    let _ = alone.on_failure(&track, FailureStage::Start, false);
    assert_eq!(
        alone.on_failure(&track, FailureStage::Start, false),
        ResilienceStep::GiveUp
    );
}

#[test]
fn at_most_three_tracks_are_skipped_in_a_row() {
    let mut state = PlaybackResilience::default();
    let mut skips = 0;
    for n in 0..10 {
        let track = id(&format!("t{n}"));
        assert!(matches!(
            state.on_failure(&track, FailureStage::Start, true),
            ResilienceStep::RetryStart { .. }
        ));
        match state.on_failure(&track, FailureStage::Start, true) {
            ResilienceStep::SkipToNext { .. } => skips += 1,
            ResilienceStep::GiveUp => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(skips, 3);

    state.reset();
    let track = id("fresh");
    let _ = state.on_failure(&track, FailureStage::Start, true);
    assert!(matches!(
        state.on_failure(&track, FailureStage::Start, true),
        ResilienceStep::SkipToNext { .. }
    ));
}

#[test]
fn a_repeated_single_track_queue_still_stops() {
    let mut state = PlaybackResilience::default();
    let track = id("loop");
    let steps: Vec<_> = (0..8)
        .map(|_| state.on_failure(&track, FailureStage::Start, true))
        .collect();
    assert_eq!(steps.last(), Some(&ResilienceStep::GiveUp));
}
