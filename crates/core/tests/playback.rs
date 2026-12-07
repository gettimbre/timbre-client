//! Headless behavioral tests for `PlaybackSession` and `ScrobbleTracker`.

use timbre_client_core::{
    PRELOAD_LOOKAHEAD_MS, PlaybackSession, RepeatMode, RightTab, SCROBBLE_MAX_MS, SCROBBLE_MIN_MS,
    ScrobbleTracker, mid_track_scrobble_threshold_ms,
};
use timbre_client_kernel::{
    AlbumId, ReplayGain, ReplayGainMode, ServerId, ThemeMode, Track, TrackId,
};

fn tid(raw: &str) -> Result<TrackId, timbre_client_kernel::InvalidId> {
    TrackId::new(raw)
}

fn sample_track(id: &str, duration_ms: u64) -> Result<Track, timbre_client_kernel::InvalidId> {
    Ok(Track {
        id: tid(id)?,
        title: format!("Track {id}"),
        sort_name: None,
        album_id: AlbumId::new("al-1")?,
        album: "Album One".to_owned(),
        display_artist: "Artist One".to_owned(),
        display_album_artist: "Artist One".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: Vec::new(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: None,
        duration_ms,
        size: 1_000_000,
        bitrate_kbps: Some(900),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: Some(24),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: None,
        created_at_ms: 0,
    })
}

#[test]
fn scrobble_threshold_handles_short_normal_long_and_never_double_scrobbles() {
    assert_eq!(mid_track_scrobble_threshold_ms(20_000), None);
    assert_eq!(
        mid_track_scrobble_threshold_ms(40_000),
        Some(SCROBBLE_MIN_MS)
    );
    assert_eq!(mid_track_scrobble_threshold_ms(180_000), Some(90_000));
    assert_eq!(
        mid_track_scrobble_threshold_ms(600_000),
        Some(SCROBBLE_MAX_MS)
    );

    // Short track (< 30s): never scrobbles mid-track; scrobbles on end only when >= 80% played.
    let mut short = ScrobbleTracker::new();
    short.reset_for_track(tid("t-short").expect("id"), 20_000, 0);
    for step in 1..=15 {
        assert_eq!(short.on_tick(step * 1_000, 1, true), None);
    }
    assert_eq!(short.accumulated_ms(), 15_000);
    assert_eq!(short.on_track_ended(), None, "75% must not scrobble");
    assert_eq!(short.on_tick(16_000, 1, true), None);
    assert_eq!(short.on_track_ended(), Some(tid("t-short").expect("id")));
    assert_eq!(short.on_track_ended(), None, "must never double-scrobble");

    // Normal 3-minute track: threshold is 90s; seeking forward or pausing must not credit time.
    let mut normal = ScrobbleTracker::new();
    normal.reset_for_track(tid("t-norm").expect("id"), 180_000, 0);
    // Simulate a big seek jump to 120s without playing through it.
    normal.on_seek(120_000);
    assert_eq!(normal.on_tick(121_000, 2, true), None);
    assert_eq!(normal.accumulated_ms(), 1_000);
    // Pause and resume at a later position.
    assert_eq!(normal.on_tick(121_000, 2, false), None);
    assert_eq!(normal.on_tick(140_000, 2, true), None);
    assert_eq!(normal.accumulated_ms(), 1_000);

    // Accumulate 89 more real seconds -> reaches exact 90s threshold.
    let mut fired = None;
    for sec in 1..=89 {
        let res = normal.on_tick(140_000 + sec * 1_000, 2, true);
        if sec < 89 {
            assert_eq!(res, None);
        } else {
            fired = res;
        }
    }
    assert_eq!(fired, Some(tid("t-norm").expect("id")));
    // Seeking back and continuing never double-scrobbles.
    normal.on_seek(0);
    assert_eq!(normal.on_tick(1_000, 3, true), None);
    assert_eq!(normal.on_track_ended(), None);

    // Long 10-minute track: capped at 4 minutes (240_000 ms).
    let mut long = ScrobbleTracker::new();
    long.reset_for_track(tid("t-long").expect("id"), 600_000, 0);
    for sec in 1..=239 {
        assert_eq!(long.on_tick(sec * 1_000, 1, true), None);
    }
    assert_eq!(
        long.on_tick(240_000, 1, true),
        Some(tid("t-long").expect("id"))
    );
}

#[test]
fn repeated_small_seeks_across_generations_never_trigger_false_scrobble() {
    let mut tracker = ScrobbleTracker::new();
    tracker.reset_for_track(tid("t-seek").expect("id"), 180_000, 0);
    // Pressing Right (+5s) repeatedly bumps `generation_id`, so none of the jumps credit.
    assert_eq!(tracker.on_tick(200, 1, true), None);
    for step in 1..=25u64 {
        assert_eq!(tracker.on_tick(step * 5_000, step + 1, true), None);
    }
    assert_eq!(tracker.accumulated_ms(), 200);
    assert!(!tracker.has_scrobbled());
}

#[test]
fn gapless_preload_promotion_advances_queue_resets_scrobble_and_rearms_lookahead() {
    let mut session = PlaybackSession::new();
    session.queue_mut().set_queue(
        vec![
            tid("t1").expect("id"),
            tid("t2").expect("id"),
            tid("t3").expect("id"),
        ],
        Some(0),
        11,
    );
    let key1 = session.allocate_track_key();
    session.set_active_track(sample_track("t1", 10_000).expect("track"), key1, 0);

    // Play a short 10s track through 8.5s and arm T-15s preload for t2.
    assert_eq!(session.tick_scrobble(4_500, 1, true), None);
    assert_eq!(session.tick_scrobble(8_500, 1, true), None);
    let (q_gen, next_id) = session
        .check_preload(8_500, 10_000)
        .expect("preload triggers");
    assert_eq!(next_id, tid("t2").expect("id"));

    let key2 = session.allocate_track_key();
    session.set_pending_preload(key2, q_gen, sample_track("t2", 25_000).expect("track"));
    assert!(session.is_pending_preload(key2));

    // TrackEnded flushes final sub-tick delta then completes short-track scrobble.
    assert_eq!(session.tick_scrobble(10_000, 1, true), None);
    assert_eq!(
        session.complete_track_scrobble(),
        Some(tid("t1").expect("id"))
    );

    // TrackStarted for preloaded key2 promotes Track B gaplessly without reloading.
    let promoted = session
        .promote_preloaded_track(key2)
        .expect("pending preload promoted");
    assert_eq!(promoted.id, tid("t2").expect("id"));
    assert_eq!(session.active_track_key(), key2);
    assert_eq!(session.queue().current_index(), Some(1));
    assert!(!session.scrobble().has_scrobbled());
    assert_eq!(session.scrobble().accumulated_ms(), 0);
    assert!(session.pending_preload().is_none());

    // Lookahead is freshly re-armed for t3.
    let (_, third_id) = session
        .check_preload(15_000, 25_000)
        .expect("preload arms for t3");
    assert_eq!(third_id, tid("t3").expect("id"));
}

#[test]
fn gapless_eof_credits_final_sub_180ms_delta_using_tracked_clock_generation() {
    let mut session = PlaybackSession::new();
    let key = session.allocate_track_key();
    // 20 s track requires >= 16_000 ms (80%) played on EOF.
    session.set_active_track(sample_track("short-eof", 20_000).expect("track"), key, 0);

    // Simulate playing under PlaybackClock generation 7 up to 15_900 ms (79.5%).
    for step in [4_000, 8_000, 12_000, 15_900] {
        assert_eq!(session.tick_scrobble(step, 7, true), None);
    }
    assert_eq!(session.scrobble_generation_id(), Some(7));
    assert_eq!(session.scrobble().accumulated_ms(), 15_900);

    // Even if Track B already bumped PlaybackClock generation to 8 in the same poll
    // tick, crediting the final 100 ms with `scrobble_generation_id()` reaches >= 80%.
    let scrobble_gen = session.scrobble_generation_id().unwrap_or(8);
    assert_eq!(session.tick_scrobble(16_050, scrobble_gen, true), None);
    assert_eq!(
        session.complete_track_scrobble(),
        Some(tid("short-eof").expect("id"))
    );
}

#[test]
fn preload_lookahead_deduplicates_per_generation_and_rearms_on_queue_mutation() {
    let mut session = PlaybackSession::new();
    session.queue_mut().set_queue(
        vec![
            tid("t1").expect("id"),
            tid("t2").expect("id"),
            tid("t3").expect("id"),
        ],
        Some(0),
        42,
    );
    let key = session.allocate_track_key();
    session.set_active_track(sample_track("t1", 60_000).expect("track"), key, 0);

    // Outside T-15s window: no preload.
    assert_eq!(
        session.check_preload(60_000 - PRELOAD_LOOKAHEAD_MS - 1, 60_000),
        None
    );

    // Enters T-15s window: fires once for current queue generation.
    let gen0 = session.queue().generation_id();
    assert_eq!(
        session.check_preload(60_000 - PRELOAD_LOOKAHEAD_MS, 60_000),
        Some((gen0, tid("t2").expect("id")))
    );
    // Repeated poll in same generation does not duplicate preload.
    assert_eq!(session.check_preload(50_000, 60_000), None);

    // Mutate queue via Play Next: bumps queue generation and triggers new preload for t4.
    session.queue_mut().play_next(tid("t4").expect("id"));
    let gen1 = session.queue().generation_id();
    assert!(gen1 > gen0);
    assert_eq!(
        session.check_preload(51_000, 60_000),
        Some((gen1, tid("t4").expect("id")))
    );
    assert_eq!(session.check_preload(52_000, 60_000), None);

    // RepeatMode::One preloads the active track itself.
    session.queue_mut().set_repeat_mode(RepeatMode::One);
    let gen2 = session.queue().generation_id();
    assert_eq!(
        session.check_preload(53_000, 60_000),
        Some((gen2, tid("t1").expect("id")))
    );
}

#[test]
fn fallback_state_and_session_snapshot_roundtrip() {
    let mut session = PlaybackSession::new();
    session.queue_mut().set_queue(
        vec![tid("a").expect("id"), tid("b").expect("id")],
        Some(1),
        7,
    );
    let key = session.allocate_track_key();
    session.set_active_track(sample_track("b", 120_000).expect("track"), key, 0);
    assert!(!session.is_fallback_active());

    session.enter_fallback();
    assert!(session.is_fallback_active());
    session.clear_fallback();
    assert!(!session.is_fallback_active());

    session.enter_fallback();
    let key2 = session.allocate_track_key();
    session.set_active_track(sample_track("a", 90_000).expect("track"), key2, 0);
    assert!(
        !session.is_fallback_active(),
        "switching tracks resets Opus fallback state"
    );

    session.set_volume(0.65);
    session.set_replay_gain(ReplayGainMode::Album);
    session.queue_mut().set_repeat_mode(RepeatMode::All);

    let snap = session.snapshot_session(
        Some(ServerId::new("home-srv").expect("valid server id")),
        42_000,
        ThemeMode::Song,
        true,
        false,
        RightTab::Lyrics,
        Some("dac-1".to_owned()),
    );
    assert_eq!(
        snap.queue,
        vec![tid("a").expect("id"), tid("b").expect("id")]
    );
    assert_eq!(snap.current_index, Some(1));
    assert_eq!(snap.position_ms, 42_000);
    assert_eq!(snap.repeat, RepeatMode::All);
    assert_eq!(snap.replay_gain_mode, ReplayGainMode::Album);
    assert_eq!(snap.right_tab, RightTab::Lyrics);

    let mut restored = PlaybackSession::new();
    restored.restore_session(&snap, 99);
    assert_eq!(
        restored.queue().visible_tracks(),
        vec![tid("a").expect("id"), tid("b").expect("id")]
    );
    assert_eq!(restored.queue().current_index(), Some(1));
    assert_eq!(restored.queue().repeat_mode(), RepeatMode::All);
    assert_eq!(restored.replay_gain(), ReplayGainMode::Album);
    assert!((restored.volume() - 0.65).abs() < 1e-6);
}

#[test]
fn restore_shuffled_session_preserves_order_current_index_and_shuffle_flag() {
    let mut session = PlaybackSession::new();
    let tracks = vec![
        tid("t1").expect("id"),
        tid("t2").expect("id"),
        tid("t3").expect("id"),
        tid("t4").expect("id"),
        tid("t5").expect("id"),
    ];
    session.queue_mut().set_queue(tracks, Some(0), 17);
    session.queue_mut().set_shuffle(true, 1_337);
    // Advance twice so the active playhead is in the middle of the shuffled order.
    let _ = session.advance_next(false);
    let _ = session.advance_next(false);
    let expected_order = session.queue().visible_tracks();
    let expected_current = session.queue().current_track().cloned();
    assert_eq!(session.queue().current_index(), Some(2));
    assert!(session.queue().is_shuffled());

    let snap = session.snapshot_session(
        Some(ServerId::new("srv-shuf").expect("server id")),
        18_500,
        ThemeMode::Song,
        true,
        true,
        RightTab::Queue,
        None,
    );
    assert!(snap.shuffle);
    assert_eq!(snap.current_index, Some(2));
    assert_eq!(snap.queue, expected_order);

    let mut restored = PlaybackSession::new();
    restored.restore_session(&snap, 99_999);
    assert!(
        restored.queue().is_shuffled(),
        "shuffle mode must remain enabled after restore"
    );
    assert_eq!(
        restored.queue().visible_tracks(),
        expected_order,
        "shuffled order must not be re-scrambled on restore"
    );
    assert_eq!(
        restored.queue().current_index(),
        Some(2),
        "current_index must not reset to 0 on shuffled restore"
    );
    assert_eq!(restored.queue().current_track().cloned(), expected_current);
}
