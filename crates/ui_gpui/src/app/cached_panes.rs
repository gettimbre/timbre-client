//! Cached workspace pane wrapper views (`SidebarPaneView`, `StagePaneView`,
//! `DrawerPaneView`) plus the uncached `OverlayHostView`. None of these views
//! host animating descendants or request animation frames, so cached subtrees
//! rebuild only on discrete state changes.

use crate::app::TimbreApp;
use gpui::{Context, Render, WeakEntity, Window, canvas, div, prelude::*, px};
use std::cell::Cell;
use std::rc::Rc;
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Cached main workspace stage wrapper capturing live painted card width for
/// responsive column grids.
pub(crate) struct StagePaneView {
    app: WeakEntity<TimbreApp>,
    measured_width_px: Rc<Cell<Option<f32>>>,
    #[cfg(all(test, feature = "spike"))]
    pub(crate) renders: Arc<AtomicU64>,
}

impl StagePaneView {
    pub(crate) fn new(
        app: WeakEntity<TimbreApp>,
        measured_width_px: Rc<Cell<Option<f32>>>,
    ) -> Self {
        Self {
            app,
            measured_width_px,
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
            app.render_main_stage(window, &tokens, cx)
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
            if let Some(toast) = app.state.recovery.toast.as_ref() {
                layer = layer.child(app.render_toast_recovery(toast, &tokens, cx));
            }
            if let Some(tls) = app.state.recovery.tls_prompt.as_ref() {
                layer = layer.child(app.render_tls_dialog(tls, &tokens, cx));
            }
            layer.into_any_element()
        })
    }
}
