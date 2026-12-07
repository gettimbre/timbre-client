//! Centralized navigation, overlay transitions, Escape handling, session
//! teardown, epoch-scoped background tasks, and audio device enumeration.

use crate::app::TimbreApp;
use crate::app::layout::shift_stage_width_for_drawer;
use crate::app::state::Route;
use crate::host::AppHost;
use gpui::{Context, ScrollStrategy, Window, point, px};
use std::sync::Arc;
use std::time::Instant;
use timbre_client_core::RightTab;
use timbre_client_kernel::AlbumId;

impl TimbreApp {
    /// Run `work` on GPUI's background executor and apply the result only if
    /// `state.session_epoch` has not changed since the task was spawned.
    pub(crate) fn spawn_scoped<T, Work, Apply>(
        &self,
        work: Work,
        apply: Apply,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        Work: FnOnce(Arc<dyn AppHost>) -> T + Send + 'static,
        Apply: FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    {
        let epoch = self.state.session_epoch;
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(host) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.session_epoch != epoch {
                    return;
                }
                apply(app, result, cx);
            });
        })
        .detach();
    }

    /// Enumerate host audio output devices on a background thread.
    pub(crate) fn spawn_device_enum(&self, notify_always: bool, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { host.list_output_devices() })
                .await;
            if let Ok(devs) = res {
                let _ = this.update(cx, |app, cx| {
                    app.state.playback.output_devices = devs;
                    if notify_always || app.state.settings_open {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Synchronize the vertical sidebar accent rail with the current route and
    /// full-page recovery visibility.
    pub(crate) fn sync_sidebar_rail(&self, now: Instant, cx: &mut Context<Self>) {
        let row = (self.state.sidebar_open && self.state.recovery.full_page.is_none())
            .then(|| self.state.nav_section().sidebar_index())
            .flatten();
        self.sidebar_rail
            .update(cx, |rail, cx| rail.set_sidebar_row(row, now, cx));
    }

    /// Transition the main workspace stage to `next`, clearing full-page
    /// recovery and transient overlays, updating focus, and syncing leaves.
    pub(crate) fn navigate(
        &mut self,
        next: Route,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let is_search = next == Route::Search;
        self.state.apply_route(next);
        self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        if let Some(win) = window {
            if is_search {
                let handle = self.search_input.read(cx).focus_handle().clone();
                handle.focus(win);
            } else {
                self.focus.focus(win);
            }
        } else if !is_search {
            self.state.needs_root_focus = true;
        }
        self.sync_sidebar_rail(Instant::now(), cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Navigate to Album Detail for `album_id` and hydrate its track list.
    pub(crate) fn open_album(
        &mut self,
        album_id: AlbumId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.navigate(
            Route::Albums {
                detail: Some(album_id.clone()),
            },
            window,
            cx,
        );
        self.action_select_album(album_id, cx);
    }

    /// Toggle or explicitly set the full-viewport Expand overlay.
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
        self.state.expand_open = next;
        self.state.settings_open = false;
        if !was_open && next {
            self.expand_lyrics
                .update(cx, |v, cx| v.begin_intro(Instant::now(), cx));
        } else if was_open && !next {
            self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        }
        self.focus.focus(window);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Toggle the right Queue/Lyrics drawer for `tab`, closing Expand if open.
    pub(crate) fn toggle_drawer_tab(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        let now = Instant::now();
        let was_open = self.state.right_drawer_open;
        let was_visible = was_open && !self.state.expand_open;
        self.state.expand_open = false;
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
                self.focus.focus(win);
            } else {
                self.state.needs_root_focus = true;
            }
            self.spawn_device_enum(true, cx);
        } else if let Some(win) = window {
            self.focus.focus(win);
        }
        cx.notify();
    }

    /// Handle global `Escape`: close TLS prompt, Expand, Settings, or back out
    /// of Album Detail to the Albums gallery.
    pub(crate) fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.recovery.tls_prompt.is_some() {
            self.state.recovery.tls_prompt = None;
            self.focus.focus(window);
            self.sync_leaf_views(cx);
            cx.notify();
        } else if self.state.expand_open {
            self.toggle_expand(Some(false), window, cx);
        } else if self.state.settings_open {
            self.toggle_settings(Some(false), Some(window), cx);
        } else if self.state.route.is_album_detail() {
            self.navigate(Route::Albums { detail: None }, Some(window), cx);
        } else {
            self.focus.focus(window);
            self.sync_leaf_views(cx);
            cx.notify();
        }
    }

    /// Clear all server-scoped playback, queue, lyrics, art cache, and catalog
    /// state while advancing `session_epoch`. Used by sign-out, explicit server
    /// switch, and onboarding reconnect onto a different server profile.
    pub(crate) fn teardown_server_state(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.host.stop();
        self.host.set_stopped_clock(0, 0);
        self.playback.queue_mut().set_queue(Vec::new(), None, 1);
        self.playback.clear_active_track();
        self.clear_lyrics_leaves(0, cx);
        self.state.reset_server_data();
        self.scrubber
            .update(cx, |v, cx| v.set_pending_position_ms(None, cx));
        self.sync_clock_labels(0, 0, cx);
        self.credential_input.update(cx, |input, cx| {
            input.set_value("", cx);
            input.configure("Device key (tbk_...)", true, cx);
        });
        self.search_input
            .update(cx, |input, cx| input.set_value("", cx));
        self.new_playlist_input
            .update(cx, |input, cx| input.set_value("", cx));
        for handle in [
            &self.album_grid_scroll,
            &self.artists_scroll,
            &self.tracks_scroll,
            &self.playlist_scroll,
            &self.folders_scroll,
            &self.queue_scroll,
        ] {
            handle.scroll_to_item(0, ScrollStrategy::Top);
        }
        let zero = point(px(0.0), px(0.0));
        self.album_detail_scroll.set_offset(zero);
        self.artist_detail_scroll.set_offset(zero);
        self.search_scroll.set_offset(zero);
        self.art_cache.update(cx, |cache, cx| {
            cache.clear_and_drop_in(window.as_deref_mut(), cx);
        });
        if let Some(win) = window {
            self.focus.focus(win);
        }
        self.expand_lyrics.update(cx, |v, _| v.clear_intro());
        self.sync_sidebar_rail(Instant::now(), cx);
        self.sync_leaf_views(cx);
        cx.notify();
    }

    /// Full local teardown from a window callback (sign-out or switch server).
    pub(crate) fn teardown_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.teardown_server_state(Some(window), cx);
    }
}
