//! `TimbreApp` constructor wiring cached workspace panes, isolated leaf views,
//! text inputs, GPU texture release hooks, artwork subscriptions, and polling.

use crate::app::TimbreApp;
use crate::app::actions_playback::unix_now_ms;
use crate::app::art_cache::{ArtGpuCache, ArtLoaded};
use crate::app::cached_panes::{DrawerPaneView, OverlayHostView, SidebarPaneView, StagePaneView};
use crate::app::expand_sheet::ExpandSheetView;
use crate::app::hero_flight::{DetailCoverProbe, HeroFlightView, StageOriginProbe};
use crate::app::init_inputs::{InputEntities, create_inputs};
use crate::app::init_leaves::{create_leaf_views, observe_lyrics_activation};
use crate::app::state::{
    AppViewState, CatalogState, ConnectionState, PlaybackUiState, SearchScope, SmoothScrollStates,
};
use crate::app::text_input::EscapeCallback;
use crate::host::{AppHost, UiPrefs};
use crate::theme::tokens_for;
use crate::views::{DrawerTabProbe, RailView, SidebarNavProbe};
use gpui::{Context, Entity, ScrollHandle, UniformListScrollHandle, Window, prelude::*};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_core::PlaybackSession;

const POLL_INTERVAL: Duration = Duration::from_millis(180);

impl TimbreApp {
    /// Construct the desktop application view wired to `host`.
    pub fn new(host: Arc<dyn AppHost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::lyrics_font::ensure_lyrics_fonts(cx);
        let ui_prefs = host.load_ui_prefs();
        let theme = ui_prefs.session.theme;
        let mut playback = PlaybackSession::new();
        playback.restore_session(&ui_prefs.session, 1);
        host.set_volume(playback.volume());
        let _ = host.set_replay_gain(playback.replay_gain());

        let state = build_initial_state(&ui_prefs);
        let art_cache = create_art_cache(cx);
        let measured_stage_width_px = Rc::new(Cell::new(None));
        let sidebar_nav_probe = Rc::new(Cell::new(SidebarNavProbe::default()));
        let drawer_tab_probe = Rc::new(Cell::new(DrawerTabProbe::default()));
        let stage_origin_probe = Rc::new(Cell::new(StageOriginProbe::default()));
        let detail_cover_probe = Rc::new(Cell::new(DetailCoverProbe::default()));
        let (sidebar_pane, stage_pane, drawer_pane) =
            create_cached_panes(&measured_stage_width_px, &stage_origin_probe, cx);
        let (sidebar_rail, drawer_rail) =
            create_rail_views(&state, &sidebar_nav_probe, &drawer_tab_probe, cx);

        let leaves = create_leaf_views(
            &host,
            theme,
            ui_prefs.session.position_ms / 1_000,
            playback.volume(),
            state.reduce_motion,
            state.lyrics_motion,
            cx,
        );
        let (overlay_host, expand_sheet, hero_flight_view) = create_overlay_views(
            &leaves.expand_ambient,
            &stage_origin_probe,
            &detail_cover_probe,
            cx,
        );
        let inputs = create_inputs(initial_server_url(&state), theme, window, cx);
        let focus_subs = wire_inputs_and_focus(&inputs, window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        let host_status = host.update_status();
        let mut app = Self {
            host,
            focus,
            _focus_subs: focus_subs,
            state,
            playback,
            art_cache,
            sidebar_pane,
            stage_pane,
            drawer_pane,
            overlay_host,
            expand_sheet,
            hero_flight_view,
            sidebar_rail,
            drawer_rail,
            sidebar_nav_probe,
            drawer_tab_probe,
            detail_cover_probe,
            measured_stage_width_px,
            ambient: leaves.ambient,
            expand_ambient: leaves.expand_ambient,
            recovery_toast_sphere: leaves.recovery_toast_sphere,
            drawer_lyrics: leaves.drawer_lyrics,
            expand_lyrics: leaves.expand_lyrics,
            lyrics_preview: leaves.lyrics_preview,
            scrubber: leaves.scrubber,
            volume_slider: leaves.volume_slider,
            bar_elapsed_label: leaves.bar_elapsed_label,
            bar_duration_label: leaves.bar_duration_label,
            server_url_input: inputs.server_url,
            credential_input: inputs.credential,
            search_input: inputs.search,
            new_playlist_input: inputs.new_playlist,
            provider_link_input: inputs.provider_link,
            setup_inputs: Vec::new(),
            album_grid_scroll: UniformListScrollHandle::new(),
            artists_scroll: UniformListScrollHandle::new(),
            tracks_scroll: UniformListScrollHandle::new(),
            playlist_scroll: UniformListScrollHandle::new(),
            remote_collection_scroll: UniformListScrollHandle::new(),
            folders_scroll: UniformListScrollHandle::new(),
            queue_scroll: UniformListScrollHandle::new(),
            album_detail_scroll: ScrollHandle::new(),
            artist_detail_scroll: ScrollHandle::new(),
            search_scroll: ScrollHandle::new(),
            sources_scroll: ScrollHandle::new(),
            remote_scroll: ScrollHandle::new(),
            favorites_scroll: ScrollHandle::new(),
            playlists_list_scroll: ScrollHandle::new(),
            settings_devices_scroll: ScrollHandle::new(),
            smooth_scrolls: SmoothScrollStates::default(),
            updates: crate::app::actions_updates::UpdatesUi::new(host_status),
            lyrics_offset_saves: crate::app::actions_stream::LyricsOffsetSaver::default(),
            art_retry: crate::app::art_tracker::ArtRetryTimer::default(),
        };

        app.start_background_tasks(ui_prefs.last_server_id, window, cx);
        app
    }

    fn start_background_tasks(
        &mut self,
        last_server_id: Option<timbre_client_kernel::ServerId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_device_enum(false, cx);
        self.start_auto_update_check(cx);
        self.start_media_controls_loop(window, cx);
        self.sync_mpris_state();
        start_polling_loops(window, cx);
        if let Some(last_id) = last_server_id {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |app, cx| app.action_connect_saved(last_id, cx));
            })
            .detach();
        }
    }
}

fn initial_server_url(state: &AppViewState) -> String {
    state.connection.saved_servers.first().map_or_else(
        || "https://127.0.0.1:4533".to_owned(),
        |s| s.base_url.clone(),
    )
}

fn build_initial_state(ui_prefs: &UiPrefs) -> AppViewState {
    let resume_ms = ui_prefs.session.position_ms;
    let restored_server_id = ui_prefs
        .session
        .server_id
        .clone()
        .or_else(|| ui_prefs.last_server_id.clone());
    let mut state = AppViewState {
        theme: ui_prefs.session.theme,
        reduce_motion: ui_prefs.session.reduce_motion,
        lyrics_motion: ui_prefs.session.lyrics_motion,
        ui_scale: ui_prefs.session.ui_scale,
        auto_report: ui_prefs.session.auto_report,
        sidebar_open: ui_prefs.session.sidebar_open,
        right_drawer_open: ui_prefs.session.right_drawer_open,
        right_tab: ui_prefs.session.right_tab,
        catalog: CatalogState {
            suggested_seed: unix_now_ms().max(1),
            ..CatalogState::default()
        },
        connection: ConnectionState {
            saved_servers: ui_prefs.servers.clone(),
            last_art_server_id: restored_server_id,
            ..ConnectionState::default()
        },
        playback: PlaybackUiState {
            selected_output_device_id: ui_prefs.session.output_device_id.clone(),
            elapsed_secs: resume_ms / 1_000,
            pending_resume_ms: (resume_ms > 0).then_some(resume_ms),
            ..PlaybackUiState::default()
        },
        ..AppViewState::default()
    };
    state.sources.remote.autoplay.enabled = ui_prefs.session.autoplay_enabled;
    state
}

fn create_art_cache(cx: &mut Context<TimbreApp>) -> Entity<ArtGpuCache> {
    let art_cache = cx.new(|_| ArtGpuCache::new());
    // Register on `App` directly (not `Context<TimbreApp>`) so GPU textures
    // are always dropped when `art_cache` is released after `TimbreApp` drops.
    (**cx)
        .observe_release(&art_cache, ArtGpuCache::clear_and_drop)
        .detach();
    // Sync ambient/sphere/scrubber immediately for the active track cover, and
    // coalesce burst thumbnail decodes into at most one deferred UI repaint.
    cx.subscribe(&art_cache, |this, _, ev: &ArtLoaded, cx| {
        let matches_active = this
            .playback
            .active_track()
            .and_then(|t| t.cover_art_id.as_ref())
            == Some(&ev.art_id);
        if matches_active {
            this.sync_ambient_palette(cx);
            cx.notify();
            return;
        }
        if !this.state.playback.art_notify_pending {
            this.state.playback.art_notify_pending = true;
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |app, cx| {
                    app.state.playback.art_notify_pending = false;
                    cx.notify();
                });
            });
        }
    })
    .detach();
    art_cache
}

fn create_rail_views(
    state: &AppViewState,
    sidebar_probe: &Rc<Cell<SidebarNavProbe>>,
    drawer_probe: &Rc<Cell<DrawerTabProbe>>,
    cx: &mut Context<TimbreApp>,
) -> (Entity<RailView>, Entity<RailView>) {
    let accent = tokens_for(state.theme).accent;
    let initial_row = state.nav_section().sidebar_index_with_home(false);
    let reduce = state.reduce_motion;
    let sb = Rc::clone(sidebar_probe);
    let dr = Rc::clone(drawer_probe);
    let initial_tab = state.right_tab;
    let sidebar_rail = cx.new(|_| RailView::new_sidebar(sb, initial_row, accent, reduce));
    let drawer_rail = cx.new(|_| RailView::new_drawer(dr, initial_tab, accent, reduce));
    (sidebar_rail, drawer_rail)
}

fn create_overlay_views(
    expand_ambient: &Entity<crate::views::AmbientView>,
    stage_origin_probe: &Rc<Cell<StageOriginProbe>>,
    detail_cover_probe: &Rc<Cell<DetailCoverProbe>>,
    cx: &mut Context<TimbreApp>,
) -> (
    Entity<OverlayHostView>,
    Entity<ExpandSheetView>,
    Entity<HeroFlightView>,
) {
    let self_entity = cx.entity();
    let weak_app = cx.weak_entity();
    let overlay_host = cx.new(|_| OverlayHostView::new(weak_app.clone()));
    let sheet_ambient = expand_ambient.clone();
    let expand_sheet = cx.new(|cx| {
        cx.observe(&self_entity, |_, _, cx| cx.notify()).detach();
        ExpandSheetView::new(weak_app.clone(), sheet_ambient)
    });
    let origin = Rc::clone(stage_origin_probe);
    let detail = Rc::clone(detail_cover_probe);
    let hero_flight_view = cx.new(|_| HeroFlightView::new(weak_app, origin, detail));
    (overlay_host, expand_sheet, hero_flight_view)
}

fn create_cached_panes(
    measured_stage_width_px: &Rc<Cell<Option<f32>>>,
    stage_origin_probe: &Rc<Cell<StageOriginProbe>>,
    cx: &mut Context<TimbreApp>,
) -> (
    Entity<SidebarPaneView>,
    Entity<StagePaneView>,
    Entity<DrawerPaneView>,
) {
    let self_entity = cx.entity();
    let weak_app = cx.weak_entity();
    let sidebar_pane = cx.new(|cx| {
        cx.observe(&self_entity, |_, _, cx| cx.notify()).detach();
        SidebarPaneView::new(weak_app.clone())
    });
    let stage_width_slot = Rc::clone(measured_stage_width_px);
    let stage_origin_slot = Rc::clone(stage_origin_probe);
    let stage_pane = cx.new(|cx| {
        cx.observe(&self_entity, |_, _, cx| cx.notify()).detach();
        StagePaneView::new(weak_app.clone(), stage_width_slot, stage_origin_slot)
    });
    let drawer_pane = cx.new(|cx| {
        cx.observe(&self_entity, |_, _, cx| cx.notify()).detach();
        DrawerPaneView::new(weak_app)
    });
    (sidebar_pane, stage_pane, drawer_pane)
}

fn start_polling_loops(window: &mut Window, cx: &mut Context<TimbreApp>) {
    TimbreApp::start_render_probe(window, cx);
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(POLL_INTERVAL).await;
            let alive = this.update(cx, TimbreApp::poll_audio_tick);
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

fn wire_inputs_and_focus(
    inputs: &InputEntities,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> Vec<gpui::Subscription> {
    wire_input_callbacks(inputs, cx);
    let search_handle = inputs.search.read(cx).focus_handle().clone();
    vec![
        cx.on_focus(&search_handle, window, |_, _, cx| cx.notify()),
        cx.on_blur(&search_handle, window, |_, _, cx| cx.notify()),
        observe_lyrics_activation(window, cx),
    ]
}

fn wire_input_callbacks(inputs: &InputEntities, cx: &mut Context<TimbreApp>) {
    let weak_esc = cx.weak_entity();
    let refocus_root: EscapeCallback = Arc::new(move |window, cx| {
        let _ = weak_esc.update(cx, |this, cx| this.focus.focus(window, cx));
    });

    let weak_search = cx.weak_entity();
    inputs.search.update(cx, |input, _| {
        input.set_on_escape(Arc::clone(&refocus_root));
        input.set_on_change(Arc::new(move |val, _window, cx| {
            let query = val.to_owned();
            let _ = weak_search.update(cx, |this, cx| {
                let was_active = !this.state.search_query.trim().is_empty();
                let now_active = !query.trim().is_empty();
                this.state.search_query = query;
                this.state.catalog.cached_search = None;
                this.search_scroll
                    .set_offset(gpui::point(crate::scale::px(0.0), crate::scale::px(0.0)));
                match this.state.sources.search_scope {
                    SearchScope::All => {
                        this.schedule_unified_search(cx);
                        if was_active != now_active {
                            this.trigger_search_motion();
                            this.sync_leaf_views(cx);
                        }
                    }
                    SearchScope::Provider(_) => {
                        this.schedule_remote_search(cx);
                    }
                    SearchScope::Library => {
                        if was_active != now_active {
                            this.trigger_search_motion();
                            this.sync_leaf_views(cx);
                        }
                    }
                }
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
        input.set_on_escape(Arc::clone(&refocus_root));
        input.set_on_submit(Arc::new(move |_, _window, cx| {
            let _ = weak_pl.update(cx, TimbreApp::action_create_playlist);
        }));
    });

    let weak_link = cx.weak_entity();
    inputs.provider_link.update(cx, |input, _| {
        input.set_on_escape(refocus_root);
        input.set_on_submit(Arc::new(move |_, _window, cx| {
            let _ = weak_link.update(cx, TimbreApp::action_submit_link_input);
        }));
    });
}
