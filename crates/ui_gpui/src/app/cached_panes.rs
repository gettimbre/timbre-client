//! Cached pane wrapper views (`SidebarPaneView`, `StagePaneView`,
//! `DrawerPaneView`) so 60/120 Hz animating leaves (`AmbientView`,
//! `SphereView`, `ScrubberView`, `LyricsView`, `ClockLabelView`) never rebuild
//! static workspace panes via `AnyView::cached(...)`.

use crate::app::TimbreApp;
use gpui::{Context, Render, WeakEntity, Window, canvas, div, prelude::*, px};
use std::cell::Cell;
use std::rc::Rc;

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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        app_entity.update(cx, |app, cx| {
            let tokens = app.theme_tokens(cx);
            app.render_sidebar(&tokens, cx)
        })
    }
}

/// Cached main workspace stage wrapper that also captures live painted card
/// width so responsive column grids adapt smoothly during pane animations.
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
            .child(stage)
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_entity) = self.app.upgrade() else {
            return div().size_full().into_any_element();
        };
        app_entity.update(cx, |app, cx| {
            let tokens = app.theme_tokens(cx);
            app.render_right_drawer(&tokens, cx).into_any_element()
        })
    }
}
