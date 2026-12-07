//! Cached workspace pane wrapper views (`SidebarPaneView`, `StagePaneView`,
//! `DrawerPaneView`) plus the uncached `OverlayHostView` so animating surfaces
//! only notify their own view and settled windows request zero frames.

use crate::app::TimbreApp;
use crate::app::motion_layer::enter_layer;
use gpui::{Context, Render, WeakEntity, Window, canvas, div, prelude::*, px};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// Cached left sidebar pane wrapper observing `TimbreApp` state updates.
pub(crate) struct SidebarPaneView {
    app: WeakEntity<TimbreApp>,
}

impl SidebarPaneView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self { app }
    }
}

impl Render for SidebarPaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let now = Instant::now();
        app_entity.update(cx, |app, cx| {
            let active_idx = app
                .state
                .recovery
                .full_page
                .is_none()
                .then(|| app.state.nav_section().sidebar_index())
                .flatten();
            let ind_frame =
                active_idx.and_then(|idx| app.state.motion.indicator_frame_for(idx, now));
            if ind_frame.is_some() {
                window.request_animation_frame();
            }
            let tokens = app.theme_tokens(cx);
            app.render_sidebar(ind_frame, &tokens, cx)
        })
    }
}

/// Cached main workspace stage wrapper that applies route entrance motion and
/// captures live painted card width for responsive column grids.
pub(crate) struct StagePaneView {
    app: WeakEntity<TimbreApp>,
    measured_width_px: Rc<Cell<Option<f32>>>,
}

impl StagePaneView {
    pub(crate) fn new(
        app: WeakEntity<TimbreApp>,
        measured_width_px: Rc<Cell<Option<f32>>>,
    ) -> Self {
        Self {
            app,
            measured_width_px,
        }
    }
}

impl Render for StagePaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let now = Instant::now();
        let (stage_frame, stage) = app_entity.update(cx, |app, cx| {
            let frame = app.state.motion.stage_frame(now);
            let fading = app.state.motion.stage_fading(now);
            let detail_frame = app.state.motion.detail_frame(now);
            if app.state.motion.stage_busy(now) {
                window.request_animation_frame();
            }
            let tokens = app.theme_tokens(cx);
            let body = app.render_main_stage(window, fading, detail_frame, &tokens, cx);
            (frame, body)
        });
        let width_slot = Rc::clone(&self.measured_width_px);
        let stage_weak = cx.weak_entity();
        let probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                let prev = width_slot.get();
                if w > 0.0 && prev.is_none_or(|p| (p - w).abs() >= 1.0) {
                    width_slot.set(Some(w));
                    if prev.is_some() {
                        let weak = stage_weak.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .child(probe)
            .child(
                enter_layer(stage_frame)
                    .size_full()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(stage),
            )
            .into_any_element()
    }
}

/// Cached right Queue / Lyrics drawer wrapper observing `TimbreApp` updates.
pub(crate) struct DrawerPaneView {
    app: WeakEntity<TimbreApp>,
}

impl DrawerPaneView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self { app }
    }
}

impl Render for DrawerPaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let now = Instant::now();
        let (open_frame, drawer) = app_entity.update(cx, |app, cx| {
            let open_frame = app.state.motion.drawer_open_frame(now);
            let tab_frame = app.state.motion.drawer_tab_frame(now);
            let underline_w = app.state.motion.drawer_underline_width(now);
            let fading = app.state.motion.drawer_fading(now);
            if app.state.motion.drawer_busy(now) {
                window.request_animation_frame();
            }
            let tokens = app.theme_tokens(cx);
            let el = app
                .render_right_drawer(tab_frame, underline_w, fading, &tokens, cx)
                .into_any_element();
            (open_frame, el)
        });

        div()
            .size_full()
            .overflow_hidden()
            .child(enter_layer(open_frame).size_full().child(drawer))
            .into_any_element()
    }
}

/// Uncached floating overlay host for Settings, recovery toasts, and TLS modals
/// so overlay entrance frames only notify this view without rebuilding cached
/// sidebar, stage, or drawer panes.
pub(crate) struct OverlayHostView {
    app: WeakEntity<TimbreApp>,
}

impl OverlayHostView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self { app }
    }
}

impl Render for OverlayHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let now = Instant::now();
        app_entity.update(cx, |app, cx| {
            let connected = app.state.connection.connected_server.is_some();
            let tokens = app.theme_tokens(cx);
            if app.state.motion.overlay_busy(now) {
                window.request_animation_frame();
            }
            let settings_frame = app.state.motion.settings_frame(now);
            let toast_frame = app.state.motion.toast_frame(now);
            let toast_fading = app.state.motion.toast_fading(now);

            let mut layer = div().relative().size_full();
            if app.state.settings_open && connected {
                layer = layer.child(app.render_settings_popover(settings_frame, &tokens, cx));
            }
            if let Some(toast) = app.state.recovery.toast.as_ref() {
                layer = layer.child(app.render_toast_recovery(
                    toast,
                    toast_frame,
                    toast_fading,
                    &tokens,
                    cx,
                ));
            }
            if let Some(tls) = app.state.recovery.tls_prompt.as_ref() {
                layer = layer.child(app.render_tls_dialog(tls, &tokens, cx));
            }
            layer.into_any_element()
        })
    }
}
