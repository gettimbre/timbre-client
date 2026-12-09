//! Behavioral tests for tracks queue windowing, stranded text-input focus
//! recovery, artwork fetch tracking epochs, and idle-settle animation gates.

use timbre_client_core::{FullPageRecovery, RecoveryAction, TlsDialogRecovery};
use timbre_client_kernel::{
    ArtId, AuthMode, InvalidId, ServerId, SphereMode, ThemeMode, TlsMismatch,
};
use timbre_ui_gpui::app::art_cache::{ArtFetchTracker, ArtSize, MAX_CONCURRENT_ART_FETCHES};
use timbre_ui_gpui::app::state::{AppViewState, PendingTlsPrompt, Route};
use timbre_ui_gpui::app::{should_animate_ambient, should_animate_sphere, tracks_window_range};
use timbre_ui_gpui::host::SavedServer;

fn sample_server() -> Result<SavedServer, InvalidId> {
    Ok(SavedServer {
        server_id: ServerId::new("srv-local")?,
        name: "Local".to_owned(),
        base_url: "https://127.0.0.1:4533".to_owned(),
        auth_mode: AuthMode::ApiKey,
        username: Some("listener".to_owned()),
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

    // Settings popover and TLS modal both hide underlying inputs so Escape closes the overlay.
    state.settings_open = true;
    assert!(state.has_stranded_input_focus(false, false, false, true));
    state.settings_open = false;

    state.recovery.tls_prompt = Some(PendingTlsPrompt {
        server_id: ServerId::new("srv-local")?,
        base_url: "https://127.0.0.1:4533".to_owned(),
        mismatch: TlsMismatch {
            host_port: "127.0.0.1:4533".to_owned(),
            observed_sha256: "aa".repeat(32),
            previous_sha256: None,
        },
        dialog: TlsDialogRecovery {
            sphere_mode: SphereMode::Locked,
            title: "Trust server".to_owned(),
            message: "Verify fingerprint".to_owned(),
            fingerprint_sha256: "aa".repeat(32),
            is_rotation: false,
            actions: vec![RecoveryAction::TrustServer, RecoveryAction::Cancel],
        },
        retry_connect: true,
        retry_saved_server: None,
    });
    assert!(state.has_stranded_input_focus(false, false, false, true));
    state.connection.connected_server = None;
    assert!(state.has_stranded_input_focus(true, false, false, false));
    state.recovery.tls_prompt = None;
    state.connection.connected_server = Some(sample_server()?);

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

    // Transient failure applies retry backoff immediately, cleared by `clear_missing`.
    assert!(tracker.finish_transient(ep0, &art, ArtSize::Mini));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), None);
    tracker.clear_missing();
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), Some(ep0));
    assert!(tracker.finish(ep0, &art, ArtSize::Mini, false));

    // `reset` advances epoch so stale completions are rejected cleanly.
    tracker.reset();
    assert_eq!(tracker.epoch(), ep0 + 1);
    assert!(!tracker.finish(ep0, &art, ArtSize::Mini, true));
    assert_eq!(tracker.begin(&art, ArtSize::Mini, false), Some(ep0 + 1));

    // Bounded UI art concurrency queues bursts past MAX_CONCURRENT_ART_FETCHES and drains LIFO.
    tracker.reset();
    let ep = tracker.epoch();
    let ids: Vec<ArtId> = (0..=MAX_CONCURRENT_ART_FETCHES + 1)
        .map(|i| ArtId::new(format!("art-burst-{i}")))
        .collect::<Result<_, _>>()?;
    for id in ids.iter().take(MAX_CONCURRENT_ART_FETCHES) {
        assert_eq!(tracker.begin(id, ArtSize::Thumb, false), Some(ep));
    }
    assert_eq!(
        tracker.begin(&ids[MAX_CONCURRENT_ART_FETCHES], ArtSize::Thumb, false),
        None
    );
    assert_eq!(
        tracker.begin(&ids[MAX_CONCURRENT_ART_FETCHES + 1], ArtSize::Thumb, false),
        None
    );
    assert!(tracker.finish(ep, &ids[0], ArtSize::Thumb, false));
    let next = tracker
        .pop_next_queued()
        .expect("queued art drains on slot free");
    assert_eq!(
        next,
        (
            ep,
            ids[MAX_CONCURRENT_ART_FETCHES + 1].clone(),
            ArtSize::Thumb
        )
    );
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

#[test]
fn artist_album_grid_side_fills_rows_evenly_across_widths() {
    use timbre_ui_gpui::app::layout::{artist_album_grid_side, fluid_album_grid, split_list_width};
    for w in [580.0_f32, 735.0, 990.0, 1630.0, 2000.0, 2800.0] {
        let (cols, side) = fluid_album_grid(w, 24.0);
        assert!((side - artist_album_grid_side(w)).abs() < f32::EPSILON);
        assert!((184.0..=252.0).contains(&side), "w={w} side={side}");
        assert!(cols >= 2, "w={w} cols={cols}");
        let cols_f = f32::from(u16::try_from(cols).unwrap());
        let used = cols_f * side + (cols_f - 1.0) * 24.0;
        assert!(used <= w + 0.5, "w={w} overflowed used={used}");
        assert!(
            w - used < w * 0.15,
            "w={w} left excessive right slack: used={used}"
        );
    }
    // Narrow Artist detail (372px) fits two crisp side-by-side cards instead of one wide card.
    let (narrow_cols, narrow_side) = fluid_album_grid(372.0, 24.0);
    assert_eq!(narrow_cols, 2);
    assert!((156.0..=180.0).contains(&narrow_side));
    // Ultrawide Artist detail (2000px) must flow past the old 5-column 1080px cap.
    let (ultra_cols, _) = fluid_album_grid(2000.0, 24.0);
    assert!(ultra_cols >= 9, "ultrawide cols={ultra_cols}");
    assert!((200.0..=280.0).contains(&split_list_width(700.0)));
    assert!((200.0..=280.0).contains(&split_list_width(2320.0)));
}

#[test]
fn nav_back_history_records_dedups_caps_at_32_and_pops_in_order() {
    let mut state = AppViewState::default();
    assert!(!state.can_go_back());
    let routes = [
        Route::Albums { detail: None },
        Route::Tracks,
        Route::Artists,
        Route::Search,
        Route::Favorites,
        Route::Playlists,
    ];
    for i in 0..40_usize {
        let next = routes[i % routes.len()].clone();
        let prev = state.route.clone();
        if state.apply_route(next) {
            state.push_nav_history(prev);
        }
    }
    assert_eq!(state.nav_back.len(), 32);
    assert!(state.can_go_back());
    let top = state.pop_nav_history().expect("pop top");
    assert_ne!(top, state.route);
    // Adjacent duplicate push is ignored.
    let len_before = state.nav_back.len();
    if let Some(last) = state.nav_back.last().cloned() {
        state.push_nav_history(last);
    }
    assert_eq!(state.nav_back.len(), len_before);
}
