//! Cover fetch scheduling: focal covers ahead of bulk thumbnails, retry
//! timing after a transient failure, and remote track artwork.

use std::time::Duration;
use timbre_client_kernel::{ArtId, Delivery, EntityKind, EntityMetadata, InvalidId, ProviderItem};
use timbre_ui_gpui::app::art_cache::{
    ArtFetchTracker, ArtSize, FOCAL_ART_RESERVE, MAX_CONCURRENT_ART_FETCHES,
};

fn ids(prefix: &str, n: usize) -> Result<Vec<ArtId>, InvalidId> {
    (0..n)
        .map(|i| ArtId::new(format!("{prefix}-{i}")))
        .collect()
}

#[test]
fn focal_covers_use_reserved_slots_past_a_full_bulk_lane() -> Result<(), InvalidId> {
    let mut tracker = ArtFetchTracker::default();
    let bulk = ids("row", MAX_CONCURRENT_ART_FETCHES + 1)?;
    for id in bulk.iter().take(MAX_CONCURRENT_ART_FETCHES) {
        assert!(tracker.begin(id, ArtSize::Mini, false).is_some());
    }
    // A search page of 25 rows used to start only 4 at a time.
    assert!(bulk.len() > 8);
    assert_eq!(
        tracker.begin(&bulk[MAX_CONCURRENT_ART_FETCHES], ArtSize::Mini, false),
        None
    );

    let focal = ids("now", FOCAL_ART_RESERVE + 1)?;
    assert!(tracker.begin(&focal[0], ArtSize::Hero, false).is_some());
    for id in focal.iter().take(FOCAL_ART_RESERVE).skip(1) {
        assert!(tracker.begin_focal(id, ArtSize::Mini, false).is_some());
    }
    assert_eq!(
        tracker.begin_focal(&focal[FOCAL_ART_RESERVE], ArtSize::Mini, false),
        None
    );

    // A freed slot goes to the waiting focal cover, not the waiting row.
    let ep = tracker.epoch();
    assert!(tracker.finish(ep, &bulk[0], ArtSize::Mini, false));
    assert_eq!(
        tracker.pop_next_queued(),
        Some((ep, focal[FOCAL_ART_RESERVE].clone(), ArtSize::Mini))
    );
    Ok(())
}

#[test]
fn now_playing_cover_jumps_out_of_the_bulk_queue() -> Result<(), InvalidId> {
    let mut tracker = ArtFetchTracker::default();
    let rows = ids("row", MAX_CONCURRENT_ART_FETCHES + 3)?;
    for id in &rows {
        let _ = tracker.begin(id, ArtSize::Mini, false);
    }
    let playing = &rows[MAX_CONCURRENT_ART_FETCHES];
    // Same id and tier as a queued search row: still started at once.
    assert!(tracker.begin_focal(playing, ArtSize::Mini, false).is_some());
    assert_eq!(tracker.begin_focal(playing, ArtSize::Mini, false), None);

    // The bulk lane drains newest first and never starts the promoted id twice.
    let ep = tracker.epoch();
    let mut drained = Vec::new();
    for row in rows.iter().take(4) {
        assert!(tracker.finish(ep, row, ArtSize::Mini, false));
        drained.extend(tracker.pop_next_queued().map(|(_, id, _)| id));
    }
    assert_eq!(
        drained,
        vec![
            rows[MAX_CONCURRENT_ART_FETCHES + 2].clone(),
            rows[MAX_CONCURRENT_ART_FETCHES + 1].clone(),
        ]
    );
    Ok(())
}

#[test]
fn transient_failure_reports_when_it_may_retry() -> Result<(), InvalidId> {
    let mut tracker = ArtFetchTracker::default();
    let art = ArtId::new("pa~0123456789abcdef0123456789abcdef")?;
    assert_eq!(tracker.retry_in(&art, ArtSize::Mini), None);
    let ep = tracker.begin(&art, ArtSize::Mini, false).ok_or(InvalidId)?;
    assert!(tracker.finish_transient(ep, &art, ArtSize::Mini));
    let wait = tracker.retry_in(&art, ArtSize::Mini);
    assert!(wait.is_some_and(|w| w > Duration::from_secs(10) && w <= Duration::from_secs(15)));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), None);
    assert_eq!(tracker.retry_in(&art, ArtSize::Thumb), None);
    Ok(())
}

#[test]
fn remote_search_track_keeps_its_cover_for_the_player() {
    let item = ProviderItem {
        id: "ytm~t._aKgAniBxY8".to_owned(),
        kind: EntityKind::Track,
        title: "Track".to_owned(),
        artists: Vec::new(),
        album_ref: None,
        album_name: None,
        duration_ms: Some(180_000),
        isrc: None,
        art_id: Some("pa~9aac27fb999471bed4e004507574faef".to_owned()),
        explicit: None,
        track_number: None,
        disc_number: None,
        year: None,
        delivery: Delivery::Timed,
        playable_formats: Vec::new(),
        provider_liked: None,
        region: None,
        meta: EntityMetadata::default(),
    };
    let cover = item
        .to_track()
        .and_then(|t| t.cover_art_id)
        .map(|a| a.as_str().to_owned());
    assert_eq!(
        cover.as_deref(),
        Some("pa~9aac27fb999471bed4e004507574faef")
    );
}
