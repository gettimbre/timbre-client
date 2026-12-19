//! Cached workspace pane wrapper views (`SidebarPaneView`, `StagePaneView`,
//! `DrawerPaneView`) plus the uncached `OverlayHostView`. None of these views
//! host animating descendants or request animation frames, so cached subtrees
//! rebuild only on discrete state changes.

use crate::app::TimbreApp;
use crate::app::hero_flight::StageOriginProbe;
use crate::app::motion::motion_wrap_fill;
use crate::scale::px;
use gpui::{
    Background, Context, Render, WeakEntity, Window, canvas, div, linear_color_stop,
    linear_gradient, prelude::*,
};
use std::cell::Cell;
use std::rc::Rc;
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Cached left sidebar pane wrapper observing `TimbreApp` state updates.
pub(crate) struct SidebarPaneView {
    app: WeakEntity<TimbreApp>,
    #[cfg(all(test, feature = "spike"))]
    pub(crate) renders: Arc<AtomicU64>,
}

impl SidebarPaneView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self {
            app,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Render for SidebarPaneView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        app_entity.update(cx, |app, cx| {
            let tokens = app.theme_tokens(cx);
            app.render_sidebar(&tokens, cx)
        })
    }
}

/// Cached main workspace stage wrapper capturing live painted card width and
/// origin for responsive column grids and hero cover flight coordinates.
pub(crate) struct StagePaneView {
    app: WeakEntity<TimbreApp>,
    measured_width_px: Rc<Cell<Option<f32>>>,
    stage_origin: Rc<Cell<StageOriginProbe>>,
    #[cfg(all(test, feature = "spike"))]
    pub(crate) renders: Arc<AtomicU64>,
}

impl StagePaneView {
    pub(crate) fn new(
        app: WeakEntity<TimbreApp>,
        measured_width_px: Rc<Cell<Option<f32>>>,
        stage_origin: Rc<Cell<StageOriginProbe>>,
    ) -> Self {
        Self {
            app,
            measured_width_px,
            stage_origin,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Render for StagePaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        let stage = app_entity.update(cx, |app, cx| {
            let tokens = app.theme_tokens(cx);
            let raw = app.render_main_stage(window, &tokens, cx);
            let sample = app.state.stage_motion.sample(Instant::now());
            let veil_bg: Background = if let Some((_, alpha)) = sample {
                match app.album_detail_card_wash(cx) {
                    Some(wash_top) => linear_gradient(
                        180.0,
                        linear_color_stop(wash_top.opacity(alpha), 0.0),
                        linear_color_stop(tokens.veil.opacity(alpha), 0.60),
                    ),
                    None => tokens.veil.opacity(alpha).into(),
                }
            } else {
                gpui::transparent_black().into()
            };
            motion_wrap_fill(raw, sample, veil_bg, 11.0)
        });
        let width_slot = Rc::clone(&self.measured_width_px);
        let origin_slot = Rc::clone(&self.stage_origin);
        let stage_weak = cx.weak_entity();
        let probe = canvas(
            move |bounds, _, cx| {
                origin_slot.set(StageOriginProbe {
                    valid: true,
                    x: crate::scale::design(bounds.origin.x),
                    y: crate::scale::design(bounds.origin.y),
                });
                let w = crate::scale::design(bounds.size.width);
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
                div()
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
/// On the Lyrics tab this renders only the static header + optional now-strip,
/// while the animating `LyricsView` sits as a root-level sibling below it.
pub(crate) struct DrawerPaneView {
    app: WeakEntity<TimbreApp>,
    #[cfg(all(test, feature = "spike"))]
    pub(crate) renders: Arc<AtomicU64>,
}

impl DrawerPaneView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self {
            app,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Render for DrawerPaneView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        app_entity.update(cx, |app, cx| {
            let tokens = app.theme_tokens(cx);
            app.render_right_drawer_pane(&tokens, cx).into_any_element()
        })
    }
}

/// Uncached floating overlay host for Settings, recovery toasts, and TLS modals.
/// Mounted via `AnyView::from(...)` so overlay paints never inherit `TimbreApp`
/// as their current view.
pub(crate) struct OverlayHostView {
    app: WeakEntity<TimbreApp>,
}

impl OverlayHostView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>) -> Self {
        Self { app }
    }
}

impl Render for OverlayHostView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        app_entity.update(cx, |app, cx| {
            let connected = app.state.connection.connected_server.is_some();
            let tokens = app.theme_tokens(cx);

            let mut layer = div().relative().size_full();
            if app.state.settings_open && connected {
                layer = layer.child(app.render_settings_popover(&tokens, cx));
            }
            if app.updates.banner_visible() && !app.state.settings_open {
                layer = layer.child(app.render_update_banner(&tokens, cx));
            }
            if let Some(toast) = app.state.recovery.toast.clone() {
                layer = layer.child(app.render_toast_recovery(&toast, &tokens, cx));
            }
            if let Some(tls) = app.state.recovery.tls_prompt.as_ref() {
                layer = layer.child(app.render_tls_dialog(tls, &tokens, cx));
            }
            if app.updates.whats_new_open {
                layer = layer.child(app.render_whats_new_modal(&tokens, cx));
            }
            layer.into_any_element()
        })
    }
}
