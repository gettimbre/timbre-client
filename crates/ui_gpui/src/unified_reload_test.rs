//! The merged library follows background syncs and plays what it shows.

use crate::app::TimbreApp;
use crate::app::state::unified::{SourceFilter, UnifiedInputs, UnifiedLibrary};
use crate::app::state::{Route, TrackSort};
use crate::host::{AppHost, SavedServer};
use crate::player_recovery_test::track;
use crate::sources_test_host::{SourcesTestHost, sample_providers};
use crate::unified_catalog_test::pitem;
use gpui::TestAppContext;
use std::sync::Arc;
use timbre_client_kernel::{AuthMode, EntityKind, ServerId, TrackId};

fn shown(lib: &UnifiedLibrary) -> Vec<String> {
    let (rows, _) = lib.tracks_around(0);
    rows.iter().map(|r| r.id().to_owned()).collect()
}

#[gpui::test]
fn background_sync_fills_the_lists_and_a_filtered_row_plays_itself(cx: &mut TestAppContext) {
    let host = Arc::new(SourcesTestHost::new(sample_providers(2)));
    let shared = Arc::clone(&host) as Arc<dyn AppHost>;
    let (app, vcx) = cx.add_window_view(|window, cx| {
        let mut app = TimbreApp::new(shared, window, cx);
        app.state.connection.connected_server = Some(SavedServer {
            server_id: ServerId::new("srv-test").expect("valid id"),
            name: "Remote".to_owned(),
            base_url: "https://127.0.0.1:4533".to_owned(),
            auth_mode: AuthMode::ApiKey,
            username: Some("listener".to_owned()),
        });
        app.state.route = Route::Albums { detail: None };
        app.action_refresh_library(cx);
        app
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let state = &app.read(cx).state;
        assert_eq!(state.route, Route::Home);
        assert_eq!(state.catalog.unified.tracks.len(), 0);
    });

    *host.library.lock().expect("lock") = (
        1,
        vec![
            pitem("prov-00~t.1", EntityKind::Track, "A"),
            pitem("prov-01~t.1", EntityKind::Track, "B"),
            pitem("prov-00~t.2", EntityKind::Track, "C"),
            pitem("prov-01~t.2", EntityKind::Track, "D"),
        ],
    );
    vcx.update(|_, cx| app.update(cx, TimbreApp::poll_audio_tick));
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            assert_eq!(a.state.catalog.unified.tracks.len(), 4);
            a.action_set_source_filter(SourceFilter::Provider("prov-01".to_owned()), cx);
            a.play_tracks_window(1, cx);
        });
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let a = app.read(cx);
        let queue = a.playback.queue();
        assert_eq!(
            queue.current_track().map(TrackId::as_str),
            Some("prov-01~t.2")
        );
        let ids = queue.visible_tracks();
        assert!(ids.iter().all(|t| t.as_str().starts_with("prov-01~")));
    });
}

#[test]
fn recently_added_keeps_the_local_order_and_a_vanished_source_is_not_filtered() {
    let local = [track("trk-1"), track("trk-2")];
    let remote = [pitem("tidal~t.1", EntityKind::Track, "Remote")];
    let inputs = |filter: SourceFilter| UnifiedInputs {
        local_tracks: &local,
        local_recent: &[1, 0],
        remote_tracks: &remote,
        track_sort: TrackSort::RecentlyAdded,
        source_filter: filter,
        ..UnifiedInputs::default()
    };
    let lib = UnifiedLibrary::build(inputs(SourceFilter::All));
    let local_ids: Vec<&str> = local.iter().rev().map(|t| t.id.as_str()).collect();
    assert_eq!(shown(&lib), [local_ids[0], local_ids[1], "tidal~t.1"]);

    let gone = UnifiedLibrary::build(inputs(SourceFilter::Provider("yandex".to_owned())));
    assert_eq!(gone.source_filter, SourceFilter::All);
    assert_eq!(shown(&gone).len(), 3);
}
