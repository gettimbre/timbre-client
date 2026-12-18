//! Headless tests of stream recovery, interface scale, and the Settings
//! sections they are controlled from.

use crate::app::TimbreApp;
use crate::host::{AppHost, SavedServer};
use crate::sources_test_host::SourcesTestHost;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::{RecoveryAction, UiScale};
use timbre_client_kernel::{
    AlbumId, AuthMode, ClientFailure, ClockSnapshot, FailureCode, PlaybackState, RecoveryKind,
    ReplayGain, ServerId, Track, TrackId,
};

/// Code of the DSP crate, which this crate does not depend on.
const DECODER_CODE: &str = "audio_dsp.decode_failed";
const DECODE_FAILED: FailureCode = FailureCode::new(DECODER_CODE);

pub(crate) fn track(id: &str) -> Track {
    Track {
        id: TrackId::new(id).expect("valid id"),
        title: format!("Title {id}"),
        sort_name: None,
        album_id: AlbumId::new("alb-1").expect("valid id"),
        album: "Album".to_owned(),
        display_artist: "Artist".to_owned(),
        display_album_artist: "Artist".to_owned(),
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
        duration_ms: 400_000,
        size: 12_000_000,
        bitrate_kbps: Some(160),
        sample_rate: Some(44_100),
        channels: Some(2),
        bit_depth: None,
        suffix: "m4a".to_owned(),
        container: Some("aac".to_owned()),
        codec: Some("aac".to_owned()),
        validator: None,
        created_at_ms: 0,
    }
}

pub(crate) fn mount<'a>(
    cx: &'a mut TestAppContext,
    queue: &[&str],
) -> (
    Entity<TimbreApp>,
    Arc<SourcesTestHost>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(SourcesTestHost::new(Vec::new()));
    let shared = Arc::clone(&host) as Arc<dyn AppHost>;
    let (app, vcx) = cx.add_window_view(|window, cx| {
        let mut app = TimbreApp::new(shared, window, cx);
        app.state.reduce_motion = true;
        app.state.sources.remote.autoplay.enabled = false;
        app.state.connection.connected_server = Some(SavedServer {
            server_id: ServerId::new("srv-test").expect("valid id"),
            name: "Local".to_owned(),
            base_url: "https://127.0.0.1:4533".to_owned(),
            auth_mode: AuthMode::ApiKey,
            username: Some("listener".to_owned()),
        });
        app
    });
    let tracks: Vec<Track> = queue.iter().map(|id| track(id)).collect();
    vcx.update(|_, cx| app.update(cx, |a, cx| a.action_play_tracks(tracks, 0, false, cx)));
    vcx.run_until_parked();
    (app, host, vcx)
}

fn break_stream(app: &Entity<TimbreApp>, vcx: &mut VisualTestContext, position_ms: u64) {
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            let snap = ClockSnapshot {
                position_ms,
                ..a.host.clock().snapshot()
            };
            a.on_decoder_error(DECODE_FAILED, snap, cx);
        });
    });
}

fn wait(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

fn opened(host: &SourcesTestHost) -> Vec<(String, u64)> {
    host.opened.lock().expect("lock").clone()
}

fn toast_title(app: &Entity<TimbreApp>, vcx: &mut VisualTestContext) -> Option<String> {
    vcx.update(|_, cx| {
        let toast = app.read(cx).state.recovery.toast.clone();
        toast.map(|t| t.title)
    })
}

#[gpui::test]
fn a_mid_track_error_reconnects_twice_at_the_same_position(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount(cx, &["a"]);
    for attempt in 1..=2 {
        break_stream(&app, vcx, 162_000);
        assert_eq!(toast_title(&app, vcx), None, "attempt {attempt}");
        wait(vcx, 1_100);
        assert_eq!(opened(&host).len(), 1 + attempt);
        assert_eq!(
            opened(&host).last(),
            Some(&("a".to_owned(), 162_000)),
            "attempt {attempt}"
        );
    }
    // The stream opened at 162 s breaks again after a few more seconds.
    break_stream(&app, vcx, 164_000);
    wait(vcx, 5_000);
    assert_eq!(opened(&host).len(), 3);
    assert_eq!(toast_title(&app, vcx).as_deref(), Some("Playback failed"));
    vcx.update(|_, cx| {
        let state = &app.read(cx).state;
        let toast = state.recovery.toast.as_ref().expect("toast");
        assert!(toast.actions.contains(&RecoveryAction::CopyLog));
        assert!(toast.actions.contains(&RecoveryAction::SendReport));
        let incident = state.recovery.last_incident.as_ref().expect("incident");
        assert_eq!(incident.track_id, "a");
        assert_eq!(incident.position_ms, 164_000);
        assert_eq!(state.playback.pending_resume_ms, Some(164_000));
    });
}

#[gpui::test]
fn a_start_failure_retries_once_then_skips_and_stops_after_three(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount(cx, &["a", "b", "c", "d", "e"]);
    for (id, next) in [("a", "b"), ("b", "c"), ("c", "d")] {
        break_stream(&app, vcx, 0);
        wait(vcx, 410);
        assert_eq!(opened(&host).last(), Some(&(id.to_owned(), 0)));
        break_stream(&app, vcx, 0);
        assert_eq!(
            toast_title(&app, vcx),
            Some(format!("Skipping Title {id}")),
            "the notice names the skipped track"
        );
        wait(vcx, 1_210);
        assert_eq!(opened(&host).last(), Some(&(next.to_owned(), 0)));
    }
    break_stream(&app, vcx, 0);
    wait(vcx, 410);
    break_stream(&app, vcx, 0);
    wait(vcx, 10_000);
    assert_eq!(opened(&host).last(), Some(&("d".to_owned(), 0)));
    assert_eq!(toast_title(&app, vcx).as_deref(), Some("Playback failed"));
}

#[gpui::test]
fn an_unreachable_server_stops_with_a_toast_and_keeps_the_queue(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount(cx, &["a", "b", "c"]);
    for _ in 0..2 {
        *host.stream_fault.lock().expect("lock") = Some(ClientFailure::new(
            FailureCode::new("ui.test_unreachable"),
            RecoveryKind::ServerUnreachable,
            "connection refused",
        ));
        break_stream(&app, vcx, 0);
        wait(vcx, 5_000);
    }
    let a = ("a".to_owned(), 0);
    assert_eq!(opened(&host), [a.clone(), a], "one retry, no skip");
    assert_eq!(toast_title(&app, vcx).as_deref(), Some("Playback failed"));
}

#[gpui::test]
fn pausing_while_waiting_cancels_the_automatic_retry(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount(cx, &["a", "b"]);
    break_stream(&app, vcx, 90_000);
    vcx.update(|_, cx| app.update(cx, TimbreApp::action_toggle_play));
    wait(vcx, 5_000);
    assert_eq!(opened(&host).len(), 1);
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            assert_eq!(a.state.playback.playback_state, PlaybackState::Paused);
            a.action_toggle_play(cx);
        });
    });
    vcx.run_until_parked();
    assert_eq!(opened(&host).last(), Some(&("a".to_owned(), 90_000)));
}

#[gpui::test]
fn settings_and_now_playing_lay_out_at_every_scale(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount(cx, &["a"]);
    vcx.simulate_resize(gpui::size(gpui::px(2_560.0), gpui::px(1_440.0)));
    for step in UiScale::STEPS {
        vcx.update(|window, cx| {
            app.update(cx, |a, cx| {
                a.state.settings_open = true;
                a.action_set_ui_scale(step, cx);
                a.toggle_expand(Some(true), window, cx);
            });
        });
        let _ = vcx.refresh();
        vcx.run_until_parked();
        vcx.update(|window, _| {
            let want = 16.0 * step.factor();
            assert!((f32::from(window.rem_size()) - want).abs() < 0.01);
        });
    }
    vcx.update(|_, cx| {
        let saved = app.read(cx).collect_ui_prefs().session;
        assert_eq!(saved.ui_scale.percent(), 140);
        assert_eq!(saved.auto_report, None);
    });
}

#[gpui::test]
fn reports_stay_off_until_the_user_agrees(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount(cx, &["a"]);
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            assert_eq!(a.state.auto_report, None);
            a.action_set_auto_report(true, cx);
            assert_eq!(a.collect_ui_prefs().session.auto_report, Some(true));
            a.state.reset_server_data();
            assert_eq!(a.state.auto_report, Some(true), "kept on server change");
        });
    });
}
