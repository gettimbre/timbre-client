//! Unit contracts for unit-progress transition springs (Expand sheet enter/exit,
//! stage tab/album slides), `MotionSlot` first-render latching and reduced-motion
//! snapping, and cached Search suggested-track regeneration.

use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{AlbumId, ArtId, ReplayGain, Track, TrackId};
use timbre_ui_gpui::app::motion::{
    EXPAND_ENTER_OMEGA, EXPAND_EXIT_OMEGA, MotionSlot, STAGE_ALBUM_OPEN_OMEGA, STAGE_TAB_OMEGA,
    Spring, UNIT_EPS_POS, UNIT_EPS_VEL,
};
use timbre_ui_gpui::app::state::CatalogState;

#[test]
fn unit_progress_springs_match_omega_timing_and_retarget_with_omega_continuity() {
    let t0 = Instant::now();
    for (omega, expected_two_pct_ms) in [
        (EXPAND_ENTER_OMEGA, 265_u64),
        (STAGE_ALBUM_OPEN_OMEGA, 243_u64),
        (EXPAND_EXIT_OMEGA, 208_u64),
        (STAGE_TAB_OMEGA, 194_u64),
    ] {
        let mut s = Spring::new_with_params(0.0, t0, omega, UNIT_EPS_POS, UNIT_EPS_VEL);
        assert!(s.retarget(1.0, t0));
        let crossing = (1..=450)
            .find(|&ms| {
                let (x, _) = s.sample(t0 + Duration::from_millis(ms));
                (1.0 - x).abs() <= 0.02
            })
            .expect("2% crossing");
        assert!(
            crossing.abs_diff(expected_two_pct_ms) <= 4,
            "omega={omega}: crossed 2% at {crossing}ms, expected ~{expected_two_pct_ms}ms"
        );
        assert!(s.settled(t0 + Duration::from_millis(550)));
    }

    let mut sheet =
        Spring::new_with_params(0.0, t0, EXPAND_ENTER_OMEGA, UNIT_EPS_POS, UNIT_EPS_VEL);
    assert!(sheet.retarget(1.0, t0));
    let t_mid = t0 + Duration::from_millis(90);
    let (x_before, v_before) = sheet.sample(t_mid);
    assert!(x_before > 0.3 && v_before > 1.0);
    assert!(sheet.retarget_with_omega(0.0, EXPAND_EXIT_OMEGA, t_mid));
    let (x_after, v_after) = sheet.sample(t_mid);
    assert!((x_after - x_before).abs() < 1e-4);
    assert!((v_after - v_before).abs() < 1e-4);
    assert!(sheet.settled(t_mid + Duration::from_millis(550)));
    assert!((sheet.sample(t_mid + Duration::from_millis(550)).0).abs() < 1e-4);
}

#[test]
fn motion_slot_latches_on_first_sample_settles_to_none_and_snaps_on_reduce_motion() {
    let mut slot = MotionSlot::idle();
    assert!(slot.sample(Instant::now()).is_none());

    slot.trigger(16.0, 0.42, STAGE_ALBUM_OPEN_OMEGA, true);
    assert!(!slot.is_active());
    assert!(slot.sample(Instant::now()).is_none());

    slot.trigger(16.0, 0.42, STAGE_ALBUM_OPEN_OMEGA, false);
    assert!(slot.is_active());
    let t_first = Instant::now() + Duration::from_millis(50);
    let (dy0, veil0) = slot.sample(t_first).expect("frame 0 active");
    assert!((dy0 - 16.0).abs() < 1e-4);
    assert!((veil0 - 0.42).abs() < 1e-4);

    let (dy_mid, veil_mid) = slot
        .sample(t_first + Duration::from_millis(80))
        .expect("mid-flight active");
    assert!(dy_mid > 0.0 && dy_mid < dy0);
    assert!(veil_mid > 0.0 && veil_mid < veil0);

    assert!(slot.sample(t_first + Duration::from_millis(600)).is_none());
    assert!(!slot.is_active());
}

#[test]
fn catalog_suggested_tracks_cache_across_renders_and_regenerate_on_refresh() {
    let tracks: Vec<Track> = (0..18_u32)
        .map(|i| Track {
            id: TrackId::new(format!("tr-{i}")).expect("id"),
            title: format!("Song {i}"),
            sort_name: None,
            album_id: AlbumId::new(format!("al-{i}")).expect("id"),
            album: format!("Album {i}"),
            display_artist: format!("Artist {i}"),
            display_album_artist: format!("Artist {i}"),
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
            cover_art_id: Some(ArtId::new(format!("art-{i}")).expect("id")),
            duration_ms: 200_000,
            size: 10_000_000,
            bitrate_kbps: Some(320),
            sample_rate: Some(44_100),
            channels: Some(2),
            bit_depth: Some(16),
            suffix: "flac".to_owned(),
            container: Some("flac".to_owned()),
            codec: Some("flac".to_owned()),
            validator: None,
            created_at_ms: u64::from(i),
        })
        .collect();

    let mut catalog = CatalogState {
        tracks: Arc::from(tracks),
        suggested_seed: 10,
        ..CatalogState::default()
    };
    catalog.ensure_suggested_tracks();
    let initial = catalog.suggested_track_ids.clone();
    assert_eq!(initial.len(), 15);

    // Repeated ensure in the same epoch does not mutate the order.
    catalog.ensure_suggested_tracks();
    assert_eq!(catalog.suggested_track_ids, initial);

    // Explicit refresh advances seed and yields a new ordering.
    catalog.refresh_suggested_tracks();
    assert_eq!(catalog.suggested_track_ids.len(), 15);
    assert_ne!(catalog.suggested_track_ids, initial);
}
