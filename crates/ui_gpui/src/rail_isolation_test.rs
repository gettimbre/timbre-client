//! Live GPUI desktop runtime test mounting the real `TimbreApp` view tree to
//! verify that continuous playback leaves and a 500 ms sidebar rail glide never
//! rebuild the cached `SidebarPaneView`, `StagePaneView`, or `DrawerPaneView`
//! panes beyond the single route-change render.

use crate::app::TimbreApp;
use crate::app::state::Route;
use crate::host::{
    AppHost, ArtworkAsset, ConnectParams, ConnectedSession, FavoritesSnapshot, PlayTrackOutcome,
    SavedServer, SyncSummary, UiPrefs,
};
use crate::spike_data::{SAMPLE_DURATION_MS, SAMPLE_RATE_HZ, sample_enhanced_lyrics};
use gpui::{App, Application, Bounds, Timer, WindowBounds, WindowOptions, prelude::*, px, size};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use timbre_client_core::{LyricsEngine, RightTab, SessionState};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, ArtId, Artist, ArtistDetail, ArtistId, AudioDeviceInfo,
    AudioEvent, AuthMode, Capabilities, ClientFailure, FailureCode, Fallible, FavoriteKind, Folder,
    FolderId, LibraryRoot, Logger, LyricsTrack, NoopLogger, PlaybackClock, PlaybackState, Playlist,
    PlaylistId, PlaylistSummary, RecoveryKind, ReplayGainMode, SavePlayQueue, ScanStatus,
    SearchEntry, ServerId, Track, TrackId,
};

struct StubHost {
    clock: Arc<PlaybackClock>,
    logger: Arc<dyn Logger>,
}

impl StubHost {
    fn new() -> Self {
        let clock = Arc::new(PlaybackClock::new());
        clock.set_track(SAMPLE_DURATION_MS, SAMPLE_RATE_HZ);
        clock.set_state(PlaybackState::Playing);
        Self {
            clock,
            logger: Arc::new(NoopLogger),
        }
    }

    fn unsupported() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            FailureCode::new("ui.stub_unsupported"),
            RecoveryKind::Internal,
            "stub",
        ))
    }
}

impl crate::host::ProviderHost for StubHost {}
impl crate::host::UpdateHost for StubHost {}

impl AppHost for StubHost {
    fn saved_servers(&self) -> Vec<SavedServer> {
        Vec::new()
    }
    fn probe_server(&self, _: &str) -> Fallible<Capabilities> {
        Err(Self::unsupported())
    }
    fn trust_tls_pin(&self, _: &ServerId, _: &str, _: &str) -> Fallible {
        Ok(())
    }
    fn connect_server(&self, _: ConnectParams) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn connect_saved_server(&self, _: &ServerId) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn connect_offline(&self, _: &ServerId) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn logout(&self, _: &ServerId) -> Fallible {
        Ok(())
    }
    fn sync_now(&self) -> Fallible<SyncSummary> {
        Err(Self::unsupported())
    }
    fn trigger_scan(&self, _: bool) -> Fallible<ScanStatus> {
        Err(Self::unsupported())
    }
    fn scan_status(&self) -> Fallible<ScanStatus> {
        Err(Self::unsupported())
    }
    fn list_albums(&self, _: AlbumSort) -> Fallible<Vec<Album>> {
        Ok(Vec::new())
    }
    fn album_detail(&self, _: &AlbumId) -> Fallible<AlbumDetail> {
        Err(Self::unsupported())
    }
    fn list_artists(&self) -> Fallible<Vec<Artist>> {
        Ok(Vec::new())
    }
    fn artist_detail(&self, _: &ArtistId) -> Fallible<(ArtistDetail, Vec<Track>)> {
        Err(Self::unsupported())
    }
    fn list_tracks(&self, _: usize, _: usize) -> Fallible<Vec<Track>> {
        Ok(Vec::new())
    }
    fn list_folders(&self) -> Fallible<Vec<LibraryRoot>> {
        Ok(Vec::new())
    }
    fn folder_detail(&self, _: &FolderId) -> Fallible<Folder> {
        Err(Self::unsupported())
    }
    fn list_favorites(&self) -> Fallible<FavoritesSnapshot> {
        Ok(FavoritesSnapshot::default())
    }
    fn list_playlists(&self) -> Fallible<Vec<PlaylistSummary>> {
        Ok(Vec::new())
    }
    fn playlist_detail(&self, _: &PlaylistId) -> Fallible<(Playlist, Vec<Track>)> {
        Err(Self::unsupported())
    }
    fn load_search_entries(&self) -> Fallible<Vec<SearchEntry>> {
        Ok(Vec::new())
    }
    fn track_by_id(&self, _: &TrackId) -> Fallible<Option<Track>> {
        Ok(None)
    }
    fn track_lyrics(&self, _: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        Ok(Vec::new())
    }
    fn offline_track_ids(&self) -> Fallible<Vec<TrackId>> {
        Ok(Vec::new())
    }
    fn offline_track_count(&self, _: &ServerId) -> usize {
        0
    }
    fn toggle_favorite(&self, _: FavoriteKind, _: &str, _: bool) -> Fallible {
        Ok(())
    }
    fn set_rating(&self, _: FavoriteKind, _: &str, _: Option<u8>) -> Fallible {
        Ok(())
    }
    fn create_playlist(&self, _: &str, _: Vec<TrackId>) -> Fallible<PlaylistSummary> {
        Err(Self::unsupported())
    }
    fn delete_playlist(&self, _: &PlaylistId) -> Fallible {
        Ok(())
    }
    fn rename_playlist(&self, _: &PlaylistId, _: &str, _: u64) -> Fallible<PlaylistSummary> {
        Err(Self::unsupported())
    }
    fn save_play_queue(&self, _: &SavePlayQueue) -> Fallible {
        Ok(())
    }
    fn report_now_playing(&self, _: &TrackId, _: u64) -> Fallible {
        Ok(())
    }
    fn submit_scrobble(&self, _: &TrackId, _: u64) -> Fallible {
        Ok(())
    }
    fn download_track_offline(&self, _: &Track) -> Fallible {
        Ok(())
    }
    fn download_album_offline(&self, _: &AlbumId) -> Fallible<usize> {
        Ok(0)
    }
    fn claim_track_key(&self, _: u64) {}
    fn notify_gapless_promoted(&self, _: u64) {}
    fn play_track(&self, _: &Track, _: u64, _: u64) -> Fallible<PlayTrackOutcome> {
        Ok(PlayTrackOutcome::Superseded)
    }
    fn preload_next(&self, _: &Track, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn splice_opus_fallback(&self, _: &Track, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn set_queue_generation(&self, _: u64) {}
    fn play(&self) {}
    fn pause(&self) {}
    fn stop(&self) -> Fallible {
        Ok(())
    }
    fn claim_seek(&self) -> u64 {
        1
    }
    fn seek_ms_claimed(&self, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn set_stopped_clock(&self, _: u64, _: u64) {}
    fn set_volume(&self, _: f32) {}
    fn set_replay_gain(&self, _: ReplayGainMode) -> Fallible {
        Ok(())
    }
    fn list_output_devices(&self) -> Fallible<Vec<AudioDeviceInfo>> {
        Ok(Vec::new())
    }
    fn active_output_device(&self) -> Option<AudioDeviceInfo> {
        None
    }
    fn switch_output_device(&self, _: Option<&str>) -> Fallible<AudioDeviceInfo> {
        Err(Self::unsupported())
    }
    fn drain_audio_events(&self) -> Vec<AudioEvent> {
        Vec::new()
    }
    fn clock(&self) -> Arc<PlaybackClock> {
        Arc::clone(&self.clock)
    }
    fn fetch_artwork(&self, _: &ArtId, _: u32) -> Fallible<Option<ArtworkAsset>> {
        Ok(None)
    }
    fn load_ui_prefs(&self) -> UiPrefs {
        UiPrefs {
            servers: Vec::new(),
            last_server_id: None,
            session: SessionState {
                right_drawer_open: true,
                right_tab: RightTab::Lyrics,
                ..SessionState::default()
            },
        }
    }
    fn save_ui_prefs(&self, _: &UiPrefs) {}
    fn logger(&self) -> Arc<dyn Logger> {
        Arc::clone(&self.logger)
    }
}

fn open_test_app_window(cx: &mut App) -> Option<gpui::WindowHandle<TimbreApp>> {
    let bounds = Bounds::centered(None, size(px(1160.0), px(720.0)), cx);
    let host: Arc<dyn AppHost> = Arc::new(StubHost::new());
    let server_id = ServerId::new("srv-test").ok()?;
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        },
        |window, cx| {
            cx.new(|cx| {
                let mut app = TimbreApp::new(host, window, cx);
                app.state.connection.connected_server = Some(SavedServer {
                    server_id,
                    name: "Local".to_owned(),
                    base_url: "https://127.0.0.1:4533".to_owned(),
                    auth_mode: AuthMode::ApiKey,
                    username: Some("tester".to_owned()),
                });
                app.state.playback.playback_state = PlaybackState::Playing;
                app.state.playback.has_lyrics = true;
                let eng = Arc::new(LyricsEngine::new(sample_enhanced_lyrics()));
                app.drawer_lyrics
                    .update(cx, |v, cx| v.set_lyrics(1, eng, cx));
                app.sync_leaf_views(cx);
                app
            })
        },
    )
    .ok()
}

#[test]
#[ignore = "opens a real GPUI desktop window; run locally with --ignored"]
fn playback_and_sidebar_rail_glide_do_not_rebuild_cached_panes() {
    let error_slot: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let err_out = Arc::clone(&error_slot);

    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let handle = open_test_app_window(cx).expect("open TimbreApp window");

        let err_task = Arc::clone(&err_out);
        cx.spawn(async move |cx| {
            Timer::after(Duration::from_millis(350)).await;
            let before = handle.update(cx, |app, window, cx| {
                let s = app.sidebar_pane.read(cx).renders.load(Ordering::Acquire);
                let g = app.stage_pane.read(cx).renders.load(Ordering::Acquire);
                let d = app.drawer_pane.read(cx).renders.load(Ordering::Acquire);
                let r = app
                    .sidebar_rail
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                app.navigate(Route::Playlists, Some(window), cx);
                (s, g, d, r)
            });
            Timer::after(Duration::from_millis(600)).await;
            let after = handle.update(cx, |app, _, cx| {
                (
                    app.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
                    app.stage_pane.read(cx).renders.load(Ordering::Acquire),
                    app.drawer_pane.read(cx).renders.load(Ordering::Acquire),
                    app.sidebar_rail
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                    app.hero_flight_view
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                )
            });
            Timer::after(Duration::from_millis(350)).await;
            let settled = handle.update(cx, |app, window, cx| {
                let s2 = app.sidebar_pane.read(cx).renders.load(Ordering::Acquire);
                let g2 = app.stage_pane.read(cx).renders.load(Ordering::Acquire);
                let d2 = app.drawer_pane.read(cx).renders.load(Ordering::Acquire);
                let r2 = app
                    .sidebar_rail
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                let e0 = app
                    .expand_sheet
                    .read(cx)
                    .render_counter()
                    .load(Ordering::Acquire);
                app.toggle_expand(Some(true), window, cx);
                (s2, g2, d2, r2, e0)
            });
            Timer::after(Duration::from_millis(650)).await;
            let after_expand = handle.update(cx, |app, window, cx| {
                let out = (
                    app.sidebar_pane.read(cx).renders.load(Ordering::Acquire),
                    app.stage_pane.read(cx).renders.load(Ordering::Acquire),
                    app.drawer_pane.read(cx).renders.load(Ordering::Acquire),
                    app.expand_sheet
                        .read(cx)
                        .render_counter()
                        .load(Ordering::Acquire),
                    app.state.expand_mounted,
                );
                app.toggle_expand(Some(false), window, cx);
                out
            });
            Timer::after(Duration::from_millis(650)).await;
            let after_close = handle.update(cx, |app, _, _| app.state.expand_mounted);
            let result = match (before, after, settled, after_expand, after_close) {
                (Ok(b), Ok(a), Ok(s), Ok(e), Ok(closed)) => {
                    verify_isolation_counters(b, a, s, e, closed)
                }
                _ => Some("failed reading TimbreApp counters".to_owned()),
            };
            if let Some(msg) = result {
                *err_task.lock().unwrap() = Some(msg);
            }
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    });

    if let Some(err) = error_slot.lock().unwrap().take() {
        panic!("Real TimbreApp rail isolation failed: {err}");
    }
}

fn verify_isolation_counters(
    (s0, g0, d0, r0): (u64, u64, u64, u64),
    (s1, g1, d1, r1, hf1): (u64, u64, u64, u64, u64),
    (s2, g2, d2, r2, e0): (u64, u64, u64, u64, u64),
    (s3, g3, d3, e1, mounted_open): (u64, u64, u64, u64, bool),
    mounted_closed: bool,
) -> Option<String> {
    if r1 <= r0 + 1 {
        Some(format!("rail did not animate: {r0}->{r1}"))
    } else if r2 != r1 {
        Some(format!("rail did not settle after glide: {r1}->{r2}"))
    } else if g1 <= g0 || g2 != g1 {
        Some(format!(
            "stage motion did not animate and settle cleanly: {g0}->{g1}->{g2}"
        ))
    } else if s1 > s0 + 1 || d1 > d0 + 1 || s2 != s1 || d2 != d1 {
        Some(format!(
            "sidebar/drawer rebuilt during stage + rail glide: sb={s0}->{s1}->{s2} dr={d0}->{d1}->{d2}"
        ))
    } else if hf1 != 0 {
        Some(format!("hero flight rendered without album open: {hf1}"))
    } else if !mounted_open || e1 <= e0 + 1 {
        Some(format!(
            "expand sheet did not animate: {e0}->{e1} mounted={mounted_open}"
        ))
    } else if s3 > s2 + 3 || g3 > g2 + 3 || d3 > d2 + 3 {
        Some(format!(
            "workspace panes rebuilt excessively during expand rise: sb={s2}->{s3} st={g2}->{g3} dr={d2}->{d3}"
        ))
    } else if mounted_closed {
        Some("expand sheet failed to unmount after exit".to_owned())
    } else {
        None
    }
}
