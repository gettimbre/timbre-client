//! Headless GPUI regression tests verifying that provider playlists (`ytm~p.*`,
//! `spotify~p.*`, `soundcloud~p.*`) open their collection page and start
//! playback instead of silently returning.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::host::{AppHost, SavedServer};
use crate::sources_test_host::SourcesTestHost;
use crate::unified_catalog_test::pitem;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::sync::Arc;
use timbre_client_kernel::{AuthMode, EntityKind, PlaybackState, ServerId};

fn mount_app(
    cx: &mut TestAppContext,
) -> (
    Entity<TimbreApp>,
    Arc<SourcesTestHost>,
    &mut VisualTestContext,
) {
    let host = Arc::new(SourcesTestHost::new(Vec::new()));
    let shared = Arc::clone(&host) as Arc<dyn AppHost>;
    let (app, vcx) = cx.add_window_view(|window, cx| {
        let mut app = TimbreApp::new(shared, window, cx);
        app.state.reduce_motion = true;
        app.state.connection.connected_server = Some(SavedServer {
            server_id: ServerId::new("srv-test").expect("valid id"),
            name: "Local".to_owned(),
            base_url: "https://127.0.0.1:4533".to_owned(),
            auth_mode: AuthMode::ApiKey,
            username: Some("listener".to_owned()),
        });
        app
    });
    let _ = vcx.refresh();
    vcx.run_until_parked();
    (app, host, vcx)
}

#[gpui::test]
fn item_page_opens_provider_playlists_as_collections(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount_app(cx);

    vcx.update(|_, cx| {
        let sources = &app.read(cx).state.sources;
        for (wire_id, provider, title) in [
            ("ytm~p.PLsoutai", "ytm", "Soutaiseiriron Mix"),
            ("spotify~p.37i9dQZF", "spotify", "Focus Flow"),
            ("soundcloud~p.12345", "soundcloud", "Night Set"),
        ] {
            let mut item = pitem(wire_id, EntityKind::Playlist, title);
            item.art_id = Some("pa~cover-1".to_owned());
            assert_eq!(
                sources.item_page(&item),
                Some(RemotePage::Collection {
                    reference: RemoteRef {
                        provider: provider.to_owned(),
                        id: wire_id.to_owned(),
                    },
                    title: title.to_owned(),
                    art_id: Some("pa~cover-1".to_owned()),
                })
            );
        }
    });
}

#[gpui::test]
fn opening_and_playing_ytm_playlist_loads_items_and_starts_playback(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount_app(cx);
    let playlist = pitem(
        "ytm~p.PLsoutai",
        EntityKind::Playlist,
        "Soutaiseiriron Best",
    );

    // Clicking a playlist row in Search opens its RemotePage::Collection and
    // fetches its items from `provider_collection_items`.
    vcx.update(|window, cx| {
        app.update(cx, |a, cx| {
            let page = a
                .state
                .sources
                .item_page(&playlist)
                .expect("playlist opens collection page");
            a.open_remote_page(page, Some(window), cx);
        });
    });
    vcx.run_until_parked();

    let (route, loaded_len, first_loaded) = vcx.update(|_, cx| {
        let a = app.read(cx);
        let items = a
            .state
            .sources
            .remote
            .collection
            .value()
            .cloned()
            .unwrap_or_default();
        (
            a.state.route.clone(),
            items.len(),
            items.first().map(|i| i.id.clone()),
        )
    });
    assert!(matches!(
        route,
        Route::Remote(RemotePage::Collection { ref reference, .. })
            if reference.provider == "ytm" && reference.id == "ytm~p.PLsoutai"
    ));
    assert_eq!(loaded_len, 100);
    assert_eq!(first_loaded.as_deref(), Some("ytm~p.PLsoutai-0"));

    // Clicking Play on a playlist item fetches its tracks and starts playback
    // immediately instead of silently returning.
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.action_play_provider_item(playlist.clone(), cx);
        });
    });
    vcx.run_until_parked();

    let (playback_state, active_id) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            a.state.playback.playback_state,
            a.playback.active_track().map(|t| t.id.as_str().to_owned()),
        )
    });
    assert_eq!(active_id.as_deref(), Some("ytm~p.PLsoutai-0"));
    assert!(matches!(
        playback_state,
        PlaybackState::Buffering | PlaybackState::Playing
    ));
    assert_eq!(
        host.opened
            .lock()
            .expect("lock")
            .first()
            .map(|(id, _)| id.as_str()),
        Some("ytm~p.PLsoutai-0")
    );
}
