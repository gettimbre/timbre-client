//! `TimbreApp` constructor wiring isolated leaf views, text inputs, GPU texture
//! release hooks, and background polling.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtGpuCache;
use crate::app::state::AppViewState;
use crate::app::text_input::{EscapeCallback, TextInput};
use crate::host::AppHost;
use crate::scrubber_element::SeekCallback;
use crate::views::{AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView};
use gpui::{Context, Entity, Timer, UniformListScrollHandle, Window, prelude::*};
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::{LyricsEngine, PlaybackSession};
use timbre_client_kernel::{LyricsTrack, SphereMode, ThemeMode};

const POLL_INTERVAL: Duration = Duration::from_millis(180);

struct LeafViews {
    ambient: Entity<AmbientView>,
    brand_sphere: Entity<SphereView>,
    onboarding_sphere: Entity<SphereView>,
    recovery_full_sphere: Entity<SphereView>,
    recovery_tls_sphere: Entity<SphereView>,
    recovery_toast_sphere: Entity<SphereView>,
    recovery_banner_sphere: Entity<SphereView>,
    search_sphere: Entity<SphereView>,
    drawer_lyrics: Entity<LyricsView>,
    expand_lyrics: Entity<LyricsView>,
    scrubber: Entity<ScrubberView>,
    expand_scrubber: Entity<ScrubberView>,
    bar_elapsed_label: Entity<ClockLabelView>,
    bar_duration_label: Entity<ClockLabelView>,
    expand_elapsed_label: Entity<ClockLabelView>,
    expand_duration_label: Entity<ClockLabelView>,
}

struct InputEntities {
    server_url: Entity<TextInput>,
    credential: Entity<TextInput>,
    search: Entity<TextInput>,
    new_playlist: Entity<TextInput>,
}

impl TimbreApp {
    /// Construct the desktop application view wired to `host`.
    pub fn new(host: Arc<dyn AppHost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ui_prefs = host.load_ui_prefs();
        let theme = ui_prefs.session.theme;
        let resume_ms = ui_prefs.session.position_ms;

        let mut playback = PlaybackSession::new();
        playback.restore_session(&ui_prefs.session, 1);
        host.set_volume(playback.volume());
        let _ = host.set_replay_gain(playback.replay_gain());

        let state = AppViewState {
            theme,
            sidebar_open: ui_prefs.session.sidebar_open,
            right_drawer_open: ui_prefs.session.right_drawer_open,
            right_tab: ui_prefs.session.right_tab,
            saved_servers: ui_prefs.servers,
            selected_output_device_id: ui_prefs.session.output_device_id,
            elapsed_secs: resume_ms / 1_000,
            pending_resume_ms: (resume_ms > 0).then_some(resume_ms),
            ..AppViewState::default()
        };

        let art_cache = cx.new(|_| ArtGpuCache::new());
        // Register on `App` directly (not `Context<TimbreApp>`) so GPU textures
        // are always dropped when `art_cache` is released after `TimbreApp` drops.
        (**cx)
            .observe_release(&art_cache, ArtGpuCache::clear_and_drop)
            .detach();
        cx.observe(&art_cache, |this, _, cx| {
            this.sync_ambient_palette(cx);
            cx.notify();
        })
        .detach();

        let leaves = create_leaf_views(
            &host,
            theme,
            state.active_sphere_mode(false),
            resume_ms / 1_000,
            cx,
        );
        let initial_url = state.saved_servers.first().map_or_else(
            || "https://127.0.0.1:4533".to_owned(),
            |s| s.base_url.clone(),
        );
        let inputs = create_inputs(initial_url, theme, cx);
        wire_input_callbacks(&inputs, cx);

        let focus = cx.focus_handle();
        focus.focus(window);

        let app = Self {
            host: Arc::clone(&host),
            focus,
            state,
            playback,
            art_cache,
            ambient: leaves.ambient,
            brand_sphere: leaves.brand_sphere,
            onboarding_sphere: leaves.onboarding_sphere,
            recovery_full_sphere: leaves.recovery_full_sphere,
            recovery_tls_sphere: leaves.recovery_tls_sphere,
            recovery_toast_sphere: leaves.recovery_toast_sphere,
            recovery_banner_sphere: leaves.recovery_banner_sphere,
            search_sphere: leaves.search_sphere,
            drawer_lyrics: leaves.drawer_lyrics,
            expand_lyrics: leaves.expand_lyrics,
            scrubber: leaves.scrubber,
            expand_scrubber: leaves.expand_scrubber,
            bar_elapsed_label: leaves.bar_elapsed_label,
            bar_duration_label: leaves.bar_duration_label,
            expand_elapsed_label: leaves.expand_elapsed_label,
            expand_duration_label: leaves.expand_duration_label,
            server_url_input: inputs.server_url,
            credential_input: inputs.credential,
            search_input: inputs.search,
            new_playlist_input: inputs.new_playlist,
            album_list_scroll: UniformListScrollHandle::new(),
            album_grid_scroll: UniformListScrollHandle::new(),
            artists_scroll: UniformListScrollHandle::new(),
            tracks_scroll: UniformListScrollHandle::new(),
            queue_scroll: UniformListScrollHandle::new(),
        };

        spawn_initial_device_enum(host, cx);
        start_polling_loop(cx);
        if let Some(last_id) = ui_prefs.last_server_id {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |app, cx| app.action_connect_saved(last_id, cx));
            })
            .detach();
        }
        app
    }
}

fn spawn_initial_device_enum(host: Arc<dyn AppHost>, cx: &mut Context<TimbreApp>) {
    cx.spawn(async move |this, cx| {
        let devices = cx
            .background_executor()
            .spawn(async move { host.list_output_devices() })
            .await;
        if let Ok(devs) = devices {
            let _ = this.update(cx, |app, cx| {
                app.state.output_devices = devs;
                if app.state.settings_open {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

fn create_leaf_views(
    host: &Arc<dyn AppHost>,
    theme: ThemeMode,
    sphere_mode: SphereMode,
    initial_elapsed_secs: u64,
    cx: &mut Context<TimbreApp>,
) -> LeafViews {
    let clock = host.clock();
    let empty_lyrics = Arc::new(LyricsEngine::new(LyricsTrack {
        language: None,
        description: None,
        synced: false,
        lines: Vec::new(),
    }));
    let weak_seek = cx.weak_entity();
    let seek_cb: SeekCallback = Arc::new(move |ms, cx| {
        let _ = weak_seek.update(cx, |app, cx| app.action_seek_ms(ms, cx));
    });

    let bar_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });
    let expand_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });

    LeafViews {
        ambient: cx.new(|_| AmbientView::new(theme, None, true)),
        brand_sphere: new_sphere("app-brand-sphere", sphere_mode, 24.0, theme, cx),
        onboarding_sphere: new_sphere("onboarding-sphere", SphereMode::Exploring, 56.0, theme, cx),
        recovery_full_sphere: new_sphere(
            "recovery-full-sphere",
            SphereMode::Offline,
            64.0,
            theme,
            cx,
        ),
        recovery_tls_sphere: new_sphere("tls-lock-sphere", SphereMode::Locked, 36.0, theme, cx),
        recovery_toast_sphere: new_sphere(
            "recovery-toast-sphere",
            SphereMode::Transcoding,
            24.0,
            theme,
            cx,
        ),
        recovery_banner_sphere: new_sphere(
            "recovery-banner-sphere",
            SphereMode::Locked,
            22.0,
            theme,
            cx,
        ),
        search_sphere: new_sphere("search-sphere", SphereMode::Exploring, 48.0, theme, cx),
        drawer_lyrics: cx.new(|_| {
            LyricsView::with_options(
                "drawer-lyrics",
                0,
                Arc::clone(&empty_lyrics),
                Arc::clone(&clock),
                theme,
                16.0,
                32.0,
                Some(Arc::clone(&seek_cb)),
            )
        }),
        expand_lyrics: cx.new(|_| {
            LyricsView::with_options(
                "expand-lyrics",
                0,
                empty_lyrics,
                Arc::clone(&clock),
                theme,
                28.0,
                52.0,
                Some(Arc::clone(&seek_cb)),
            )
        }),
        scrubber: cx.new(|_| {
            ScrubberView::with_on_seek(
                "bar-scrubber",
                Arc::clone(&clock),
                theme,
                Arc::clone(&seek_cb),
            )
        }),
        expand_scrubber: cx
            .new(|_| ScrubberView::with_on_seek("exp-scrubber", clock, theme, seek_cb)),
        bar_elapsed_label,
        bar_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
        expand_elapsed_label,
        expand_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
    }
}

fn create_inputs(
    initial_url: String,
    theme: ThemeMode,
    cx: &mut Context<TimbreApp>,
) -> InputEntities {
    InputEntities {
        server_url: cx.new(|cx| {
            TextInput::new(
                "onboarding-url",
                "https://127.0.0.1:4533",
                initial_url,
                false,
                theme,
                4.0,
                cx,
            )
        }),
        credential: cx.new(|cx| {
            TextInput::new(
                "onboarding-cred",
                "Device key (tbk_...)",
                "",
                true,
                theme,
                4.0,
                cx,
            )
        }),
        search: cx.new(|cx| {
            TextInput::new(
                "global-search-input",
                "Search tracks, artists, albums...",
                "",
                false,
                theme,
                8.0,
                cx,
            )
        }),
        new_playlist: cx.new(|cx| {
            TextInput::new(
                "new-playlist-input",
                "New playlist name",
                "",
                false,
                theme,
                4.0,
                cx,
            )
        }),
    }
}

fn start_polling_loop(cx: &mut Context<TimbreApp>) {
    cx.spawn(async move |this, cx| {
        loop {
            Timer::after(POLL_INTERVAL).await;
            let alive = this.update(cx, TimbreApp::poll_audio_tick);
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

fn wire_input_callbacks(inputs: &InputEntities, cx: &mut Context<TimbreApp>) {
    let weak_esc = cx.weak_entity();
    let refocus_root: EscapeCallback = Arc::new(move |window, cx| {
        let _ = weak_esc.update(cx, |this, _| this.focus.focus(window));
    });

    let weak_search = cx.weak_entity();
    inputs.search.update(cx, |input, _| {
        input.set_on_escape(Arc::clone(&refocus_root));
        input.set_on_change(Arc::new(move |val, _window, cx| {
            let query = val.to_owned();
            let _ = weak_search.update(cx, |this, cx| {
                this.state.search_query = query;
                this.sync_leaf_views(cx);
                cx.notify();
            });
        }));
    });

    let weak_url = cx.weak_entity();
    inputs.server_url.update(cx, |input, _| {
        input.set_on_escape(Arc::clone(&refocus_root));
        input.set_on_submit(Arc::new(move |_, _window, cx| {
            let _ = weak_url.update(cx, TimbreApp::action_probe_server);
        }));
    });

    let weak_cred = cx.weak_entity();
    inputs.credential.update(cx, |input, _| {
        input.set_on_escape(Arc::clone(&refocus_root));
        input.set_on_submit(Arc::new(move |_, _window, cx| {
            let _ = weak_cred.update(cx, TimbreApp::action_connect_onboarding);
        }));
    });

    let weak_pl = cx.weak_entity();
    inputs.new_playlist.update(cx, |input, _| {
        input.set_on_escape(refocus_root);
        input.set_on_submit(Arc::new(move |_, _window, cx| {
            let _ = weak_pl.update(cx, TimbreApp::action_create_playlist);
        }));
    });
}

fn new_sphere(
    id: &'static str,
    mode: SphereMode,
    size_px: f32,
    theme: ThemeMode,
    cx: &mut Context<TimbreApp>,
) -> Entity<SphereView> {
    cx.new(|_| SphereView::new(id, mode, size_px, theme, true))
}
