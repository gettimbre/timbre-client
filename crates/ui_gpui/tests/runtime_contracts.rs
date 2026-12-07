//! Behavioral tests for tracks queue windowing, stranded text-input focus
//! recovery, artwork fetch tracking epochs, and idle-settle animation gates.

use timbre_client_core::{FullPageRecovery, RecoveryAction};
use timbre_client_kernel::{ArtId, AuthMode, InvalidId, ServerId, SphereMode, ThemeMode};
use timbre_ui_gpui::app::art_cache::{ArtFetchTracker, ArtSize};
use timbre_ui_gpui::app::state::{AppViewState, Route};
use timbre_ui_gpui::app::{should_animate_ambient, should_animate_sphere, tracks_window_range};
use timbre_ui_gpui::host::SavedServer;

fn sample_server() -> Result<SavedServer, InvalidId> {
    Ok(SavedServer {
        server_id: ServerId::new("srv-local")?,
        name: "Local".to_owned(),
        base_url: "https://127.0.0.1:4533".to_owned(),
        auth_mode: AuthMode::ApiKey,
        username: Some("anuar".to_owned()),
    })
}

#[test]
fn tracks_window_range_clamps_boundaries_and_centers_selection() {
    assert_eq!(tracks_window_range(0, 0), (0, 0, 0));
    assert_eq!(tracks_window_range(0, 10), (0, 10, 0));
    assert_eq!(tracks_window_range(5, 10), (0, 10, 5));
    assert_eq!(tracks_window_range(20, 1_000), (0, 500, 20));
    assert_eq!(tracks_window_range(150, 1_000), (100, 600, 50));
    assert_eq!(tracks_window_range(900, 1_000), (850, 1_000, 50));
    assert_eq!(tracks_window_range(999, 10), (0, 10, 9));
}

#[test]
fn stranded_input_focus_detects_unmounted_inputs_across_routes_and_overlays()
-> Result<(), InvalidId> {
    let mut state = AppViewState::default();

    // Onboarding screen: server_url and credential inputs are mounted.
    assert!(!state.has_stranded_input_focus(true, false, false, false));
    assert!(!state.has_stranded_input_focus(false, true, false, false));
    assert!(state.has_stranded_input_focus(false, false, true, false));
    assert!(state.has_stranded_input_focus(false, false, false, true));

    // Connected on Albums: all four inputs are unmounted.
    state.connection.connected_server = Some(sample_server()?);
    state.route = Route::Albums { detail: None };
    assert!(state.has_stranded_input_focus(true, false, false, false));
    assert!(state.has_stranded_input_focus(false, true, false, false));
    assert!(state.has_stranded_input_focus(false, false, true, false));
    assert!(state.has_stranded_input_focus(false, false, false, true));
    assert!(!state.has_stranded_input_focus(false, false, false, false));

    // Connected on Search: only search input is mounted.
    state.route = Route::Search;
    assert!(!state.has_stranded_input_focus(false, false, true, false));
    assert!(state.has_stranded_input_focus(false, false, false, true));

    // Connected on Playlists: only playlist input is mounted.
    state.route = Route::Playlists;
    assert!(!state.has_stranded_input_focus(false, false, false, true));
    assert!(state.has_stranded_input_focus(false, false, true, false));

    // Expand hides workspace inputs.
    state.expand_open = true;
    assert!(state.has_stranded_input_focus(false, false, false, true));
    state.expand_open = false;

    // Full-page recovery hides both workspace and onboarding inputs.
    state.recovery.full_page = Some(FullPageRecovery {
        sphere_mode: SphereMode::Offline,
        title: "Offline".to_owned(),
        message: "Server unreachable".to_owned(),
        preserve_queue_and_playhead: false,
        actions: vec![RecoveryAction::RetryConnection],
    });
    assert!(state.has_stranded_input_focus(false, false, false, true));
    state.connection.connected_server = None;
    assert!(state.has_stranded_input_focus(true, false, false, false));
    Ok(())
}

#[test]
fn art_fetch_tracker_separates_sizes_ignores_transient_errors_and_gates_epochs()
-> Result<(), InvalidId> {
    let mut tracker = ArtFetchTracker::default();
    let art = ArtId::new("art-1")?;

    // Already cached suppresses fetch.
    assert_eq!(tracker.begin(&art, ArtSize::Mini, true), None);

    // Duplicate in-flight for same size is suppressed, while another size proceeds.
    let ep0 = tracker
        .begin(&art, ArtSize::Mini, false)
        .expect("mini epoch");
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), None);
    let ep_thumb = tracker
        .begin(&art, ArtSize::Thumb, false)
        .expect("thumb epoch");
    assert_eq!(ep0, ep_thumb);

    // Transient error (`not_found = false`) clears in-flight without poisoning missing.
    assert!(tracker.finish(ep0, &art, ArtSize::Mini, false));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), Some(ep0));

    // Confirmed `not_found = true` suppresses future fetches for that tier only.
    assert!(tracker.finish(ep0, &art, ArtSize::Mini, true));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), None);
    assert!(tracker.finish(ep_thumb, &art, ArtSize::Thumb, false));
    assert_eq!(tracker.begin(&art, ArtSize::Thumb, false), Some(ep0));

    // `clear_missing` allows retrying previously missing artwork.
    tracker.clear_missing();
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), Some(ep0));

    // `reset` advances epoch so stale completions are rejected cleanly.
    tracker.reset();
    assert_eq!(tracker.epoch(), ep0 + 1);
    assert!(!tracker.finish(ep0, &art, ArtSize::Mini, true));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), Some(ep0 + 1));
    Ok(())
}

#[test]
fn ambient_and_sphere_idle_gates_only_animate_active_states() {
    assert!(!should_animate_ambient(ThemeMode::Mono, true, true));
    assert!(!should_animate_ambient(ThemeMode::Light, true, true));
    assert!(!should_animate_ambient(ThemeMode::Song, false, true));
    assert!(!should_animate_ambient(ThemeMode::Song, true, false));
    assert!(should_animate_ambient(ThemeMode::Song, true, true));

    assert!(should_animate_sphere(SphereMode::Playing));
    assert!(should_animate_sphere(SphereMode::Scanning));
    assert!(should_animate_sphere(SphereMode::Syncing));
    assert!(should_animate_sphere(SphereMode::Downloading));
    assert!(should_animate_sphere(SphereMode::Searching));
    assert!(should_animate_sphere(SphereMode::Transcoding));

    assert!(!should_animate_sphere(SphereMode::Exploring));
    assert!(!should_animate_sphere(SphereMode::Offline));
    assert!(!should_animate_sphere(SphereMode::Locked));
    assert!(!should_animate_sphere(SphereMode::Drifting));
}
