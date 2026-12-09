//! Concurrency and behavioral tests for `timbre_client_kernel::PlaybackClock`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use timbre_client_kernel::clock::MAX_VOLUME_MILLI;
use timbre_client_kernel::{ClockAdvance, PlaybackClock, PlaybackState};

#[test]
fn advances_samples_clamps_to_duration_and_bumps_generation() {
    let clock = PlaybackClock::new();
    let gen1 = clock.set_track(10_000, 48_000);
    assert_eq!(gen1, 2);
    clock.set_state(PlaybackState::Playing);

    clock.advance_samples(48_000);
    assert_eq!(clock.position_ms(), 1_000);
    assert!((clock.progress() - 0.1).abs() < 1e-5);
    assert!(!clock.advance_samples_for_generation(gen1 + 99, 48_000));
    assert_eq!(clock.position_ms(), 1_000);

    clock.advance_samples(48_000 * 20);
    assert_eq!(clock.position_ms(), 10_000);
    assert!((clock.progress() - 1.0).abs() < 1e-5);

    let gen2 = clock.seek_ms(3_500);
    assert_eq!(gen2, 3);
    assert_eq!(clock.position_ms(), 3_500);

    let gen3 = clock.reset_generation();
    assert_eq!(gen3, 4);
    assert_eq!(clock.position_ms(), 0);

    clock.set_volume_milli(1_500);
    assert_eq!(clock.volume_milli(), MAX_VOLUME_MILLI);
}

#[test]
fn concurrent_track_swaps_and_advances_never_expose_torn_snapshots() {
    let clock = Arc::new(PlaybackClock::new());
    clock.set_track(10_000, 48_000);
    let done = Arc::new(AtomicBool::new(false));

    let c_swap = Arc::clone(&clock);
    let d_swap = Arc::clone(&done);
    let swapper = thread::spawn(move || {
        for i in 0..8_000_u32 {
            if i % 2 == 0 {
                c_swap.set_track(10_000, 48_000);
            } else {
                c_swap.set_track(200_000, 96_000);
            }
        }
        d_swap.store(true, std::sync::atomic::Ordering::Release);
    });

    let c_adv = Arc::clone(&clock);
    let d_adv = Arc::clone(&done);
    let advancer = thread::spawn(move || {
        while !d_adv.load(std::sync::atomic::Ordering::Acquire) {
            c_adv.advance_samples(4_800);
        }
    });

    let mut last_gen = 0;
    while !done.load(std::sync::atomic::Ordering::Acquire) {
        let snap = clock.snapshot();
        assert!(
            snap.generation_id >= last_gen,
            "generation must never regress"
        );
        last_gen = snap.generation_id;
        if snap.sample_rate == 48_000 {
            assert_eq!(snap.duration_ms, 10_000);
            assert!(snap.position_samples <= 480_000);
        } else {
            assert_eq!(snap.sample_rate, 96_000);
            assert_eq!(snap.duration_ms, 200_000);
            assert!(snap.position_samples <= 19_200_000);
        }
    }

    swapper.join().unwrap();
    advancer.join().unwrap();
}

#[test]
fn atomic_set_track_at_and_wait_free_try_methods_never_expose_zero_offset() {
    let clock = PlaybackClock::new();
    let gen1 = clock.set_track_at(10_000, 96_000, 480_000);
    let snap = clock.snapshot();
    assert_eq!(snap.generation_id, gen1);
    assert_eq!(snap.sample_rate, 96_000);
    assert_eq!(snap.position_samples, 480_000);
    assert_eq!(snap.position_ms, 5_000);

    // Wait-free `try_set_track_at` clamps offset to duration_ms and bumps generation.
    let gen2 = clock
        .try_set_track_at(2_000, 48_000, 999_999)
        .expect("uncontended try_set_track_at");
    assert_eq!(gen2, gen1 + 1);
    assert_eq!(clock.snapshot().position_samples, 96_000);
    assert_eq!(clock.snapshot().position_ms, 2_000);

    let gen3 = clock.try_seek_ms(750).expect("uncontended try_seek_ms");
    assert_eq!(gen3, gen2 + 1);
    assert_eq!(clock.snapshot().position_ms, 750);
}

#[test]
fn try_advance_samples_distinguishes_applied_and_stale() {
    let clock = PlaybackClock::new();
    let gen1 = clock.set_track(10_000, 48_000);
    assert_eq!(
        clock.try_advance_samples_for_generation(gen1, 24_000),
        ClockAdvance::Applied
    );
    assert_eq!(clock.position_ms(), 500);
    assert_eq!(
        clock.try_advance_samples_for_generation(gen1 + 1, 24_000),
        ClockAdvance::Stale
    );
    assert_eq!(clock.position_ms(), 500);
}
