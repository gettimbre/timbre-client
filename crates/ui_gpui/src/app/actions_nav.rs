//! Centralized navigation, overlay transitions, Escape handling, session
//! teardown, epoch-scoped background tasks, and audio device enumeration.

use crate::app::TimbreApp;
use crate::app::hero_flight::{HeroFlightState, find_known_album};
use crate::app::layout::shift_stage_width_for_drawer;
use crate::app::motion::{
    SEARCH_BODY_OMEGA, STAGE_ALBUM_BACK_OMEGA, STAGE_ALBUM_OPEN_OMEGA, STAGE_TAB_OMEGA,
};
use crate::app::state::Route;
use gpui::{Bounds, Context, Pixels, Window};
use std::time::{Duration, Instant};
use timbre_client_core::RightTab;
use timbre_client_kernel::AlbumId;

impl TimbreApp {
    /// Synchronize the vertical sidebar accent rail with the current route and
    /// full-page recovery visibility.
    pub(crate) fn sync_sidebar_rail(&self, now: Instant, cx: &mut Context<Self>) {
        let section = self.state.nav_section();
        let show_sources =
            !self.state.connection.offline_mode && self.state.sources.has_providers();
        let show_home = show_sources && !self.state.home.unsupported;
        let hidden = (section == crate::app::state::NavSection::Sources && !show_sources)
            || (section == crate::app::state::NavSection::Home && !show_home);
        let row = (self.state.sidebar_open && self.state.recovery.full_page.is_none() && !hidden)
            .then(|| section.sidebar_index_with_home(show_home))
            .flatten();
        self.sidebar_rail
            .update(cx, |rail, cx| rail.set_sidebar_row(row, now, cx));
    }

    /// Arm a short spring-slide + surface veil for the Search body (filter tab
    /// switches, suggested/results phase flips, and Refresh, never per keystroke).
    pub(crate) fn trigger_search_motion(&mut self) {
        self.trigger_search_motion_dir(10.0);
    }

    /// Arm a directional spring-slide + surface veil for the Search body.
    pub(crate) fn trigger_search_motion_dir(&mut self, dy_px: f32) {
        self.state
            .search_motion
            .trigger(dy_px, 0.34, SEARCH_BODY_OMEGA, self.state.reduce_motion);
    }

    /// Transition the main workspace stage to `next`, recording history,
    /// clearing full-page recovery and transient overlays, arming stage motion,
    /// updating focus, and syncing leaves.
    pub(crate) fn navigate(
        &mut self,
        next: Route,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.navigate_with_history(next, true, window, cx);
    }

    /// Navigate back through history (or return to Albums when on Album Detail).
    pub(crate) fn go_back(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(prev) = self.state.pop_nav_history() {
            self.navigate_with_history(prev, false, window, cx);
        } else if self.state.route.is_album_detail() {
            self.navigate_with_history(Route::Albums { detail: None }, false, window, cx);
        }
    }

    fn navigate_with_history(
        &mut self,
        next: Route,
        record_history: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let prev_route = self.state.route.clone();
        let show_home = !self.state.connection.offline_mode
            && self.state.sources.has_providers()
            && !self.state.home.unsupported;
        let prev_idx = prev_route.section().sidebar_index_with_home(show_home);
        let next_idx = next.section().sidebar_index_with_home(show_home);
        let is_search = next == Route::Search;
        let changed = self.state.apply_route(next);
        if changed && record_history {
            self.state.push_nav_history(prev_route.clone());
        }
        self.smooth_scrolls.cancel_all();
        self.state.search_motion.clear();
        self.state.sources.link_flow_motion.clear();
        self.state.sources.collections_motion.clear();
        self.state.sources.picker_motion.clear();
        if self.state.expand_mounted {
            let reduce = self.state.reduce_motion;
            self.state.expand_mounted = self
                .expand_sheet
                .update(cx, |sheet, cx| sheet.set_open(false, reduce, cx));
            if !self.state.expand_mounted {
                self.state.expand_bar_dark = false;
                self.state.expand_controls_dark = false;
            }
        }
        if changed {
            let reduce = self.state.reduce_motion;
            if self.state.route.is_detail_page() && (record_history || !prev_route.is_detail_page())
            {
                self.state
                    .stage_motion
                    .trigger(16.0, 0.42, STAGE_ALBUM_OPEN_OMEGA, reduce);
            } else if prev_route.is_detail_page() {
                self.state
                    .stage_motion
                    .trigger(-12.0, 0.35, STAGE_ALBUM_BACK_OMEGA, reduce);
            } else {
                let dy = match (prev_idx, next_idx) {
                    (Some(a), Some(b)) if b < a => -10.0,
                    _ => 10.0,
                };
                self.state
                    .stage_motion
                    .trigger(dy, 0.36, STAGE_TAB_OMEGA, reduce);
            }
        }
        if self.state.route == Route::Home {
            self.ensure_home_loaded(cx);
        }
        if let Some(page) = self.state.route.remote_page().cloned() {
            self.ensure_remote_page(&page, cx);
        }
        self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        if let Some(win) = window {
            if is_search {
                let handle = self.search_input.read(cx).focus_handle().clone();
                handle.focus(win, cx);
            } else {
                self.focus.focus(win, cx);
            }
        } else if !is_search {
            self.state.needs_root_focus = true;
        }
        self.sync_sidebar_rail(Instant::now(), cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Navigate to Album Detail for `album_id` without a source cover rect.
    pub(crate) fn open_album(
        &mut self,
        album_id: AlbumId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.open_album_from(album_id, None, 8.0, window, cx);
    }

    /// Navigate to Album Detail for `album_id`, launching a shared-element
    /// hero cover flight when `src_bounds` is known and motion is enabled.
    pub(crate) fn open_album_from(
        &mut self,
        album_id: AlbumId,
        src_bounds: Option<Bounds<Pixels>>,
        src_radius: f32,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if album_id.is_unknown() {
            return;
        }
        self.navigate(
            Route::Albums {
                detail: Some(album_id.clone()),
            },
            window,
            cx,
        );
        if !self.state.reduce_motion
            && let Some(bounds) = src_bounds
            && let Some(album) = find_known_album(&self.state, &album_id)
        {
            self.state.hero_flight = Some(HeroFlightState::new(
                album.id.clone(),
                album.name.clone(),
                album.cover_art_id.clone(),
                self.state.route_gen,
                bounds,
                src_radius,
            ));
            self.hero_flight_view.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
        self.action_select_album(album_id, cx);
    }

    /// Update transport-bar and caption-button polarity when the rising or
    /// falling Expand sheet crosses their vertical bands.
    pub(crate) fn sync_expand_chrome_polarity(
        &mut self,
        bar_dark: bool,
        controls_dark: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.expand_bar_dark == bar_dark
            && self.state.expand_controls_dark == controls_dark
        {
            return;
        }
        self.state.expand_bar_dark = bar_dark;
        self.state.expand_controls_dark = controls_dark;
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Toggle or explicitly set the full-viewport Expand sheet.
    pub(crate) fn toggle_expand(
        &mut self,
        open: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = open.unwrap_or(!self.state.expand_open);
        if self.state.expand_open == next && !self.state.settings_open {
            return;
        }
        let was_open = self.state.expand_open;
        let was_mounted = self.state.expand_mounted;
        let reduce = self.state.reduce_motion;
        self.state.expand_open = next;
        self.state.settings_open = false;
        self.state.expand_mounted = self
            .expand_sheet
            .update(cx, |sheet, cx| sheet.set_open(next, reduce, cx));
        if reduce {
            self.state.expand_bar_dark = next;
            self.state.expand_controls_dark = next;
        } else if !self.state.expand_mounted {
            self.state.expand_bar_dark = false;
            self.state.expand_controls_dark = false;
        }
        if !was_open && !was_mounted && next {
            // Delay the 180ms glyph fade slightly so lyrics arrive cleanly as
            // the rising sheet nears the top without blinking.
            let intro_start = Instant::now() + Duration::from_millis(120);
            self.expand_lyrics
                .update(cx, |v, cx| v.begin_intro(intro_start, cx));
        } else if was_open && !next {
            self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        }
        self.focus.focus(window, cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Toggle the right Queue/Lyrics drawer for `tab`, closing Expand if open.
    pub(crate) fn toggle_drawer_tab(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        let now = Instant::now();
        let was_open = self.state.right_drawer_open;
        let was_visible = was_open && !self.state.expand_open;
        let reduce = self.state.reduce_motion;
        self.state.expand_open = false;
        if self.state.expand_mounted {
            self.state.expand_mounted = self
                .expand_sheet
                .update(cx, |sheet, cx| sheet.set_open(false, reduce, cx));
        }
        self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        if was_visible && self.state.right_tab == tab {
            self.state.right_drawer_open = false;
        } else {
            self.state.right_drawer_open = true;
            self.state.right_tab = tab;
        }
        if self.state.right_drawer_open {
            let active_tab = self.state.right_tab;
            self.drawer_rail.update(cx, |rail, cx| {
                rail.set_drawer_tab(active_tab, !was_visible, now, cx);
            });
        }
        if was_open != self.state.right_drawer_open {
            let shifted = shift_stage_width_for_drawer(
                self.measured_stage_width_px.get(),
                self.state.right_drawer_open,
            );
            self.measured_stage_width_px.set(shifted);
        }
        self.sync_leaf_views(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Close the right Queue/Lyrics drawer.
    pub(crate) fn close_drawer(&mut self, cx: &mut Context<Self>) {
        if !self.state.right_drawer_open {
            return;
        }
        self.state.right_drawer_open = false;
        let shifted = shift_stage_width_for_drawer(self.measured_stage_width_px.get(), false);
        self.measured_stage_width_px.set(shifted);
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Switch the active tab inside an already-open right drawer.
    pub(crate) fn set_drawer_tab(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        if self.state.right_tab == tab {
            return;
        }
        self.state.right_tab = tab;
        self.drawer_rail.update(cx, |rail, cx| {
            rail.set_drawer_tab(tab, false, Instant::now(), cx);
        });
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Toggle or explicitly set the Settings popover, refreshing output devices
    /// whenever opened.
    pub(crate) fn toggle_settings(
        &mut self,
        open: Option<bool>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let next = open.unwrap_or(!self.state.settings_open);
        self.state.settings_open = next;
        if next {
            if let Some(win) = window {
                self.focus.focus(win, cx);
            } else {
                self.state.needs_root_focus = true;
            }
            self.spawn_device_enum(true, cx);
            self.refresh_server_updates(cx);
        } else {
            self.smooth_scrolls.settings_devices.cancel();
            if let Some(win) = window {
                self.focus.focus(win, cx);
            }
        }
        cx.notify();
    }

    /// Handle global `Escape`: close TLS prompt, Expand, Settings, or back out
    /// of Album Detail to the Albums gallery.
    pub(crate) fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.recovery.tls_prompt.is_some() {
            self.state.recovery.tls_prompt = None;
            self.focus.focus(window, cx);
            self.sync_leaf_views(cx);
            cx.notify();
        } else if self.state.expand_open {
            self.toggle_expand(Some(false), window, cx);
        } else if self.state.settings_open {
            self.toggle_settings(Some(false), Some(window), cx);
        } else if self.state.sources.active_link.is_some() && self.state.route == Route::Sources {
            self.action_cancel_provider_link(cx);
            self.focus.focus(window, cx);
        } else if self.state.route.is_album_detail() {
            self.go_back(Some(window), cx);
        } else {
            self.focus.focus(window, cx);
            self.sync_leaf_views(cx);
            cx.notify();
        }
    }
}
