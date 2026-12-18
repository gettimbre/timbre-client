//! Dedicated spring-driven full-viewport Expand sheet (`ExpandSheetView`).
//!
//! Rises smoothly from behind the bottom `76px` transport bar on open and
//! dismisses back down on close with continuous velocity carryover on mid-flight
//! reversals. Hosts its own `expand_ambient` over an opaque base so the
//! workspace ambient behind the sheet never flashes or bleeds through.

use crate::app::TimbreApp;
use crate::app::expand::expand_backdrop;
use crate::app::motion::{
    EXPAND_ENTER_OMEGA, EXPAND_EXIT_OMEGA, Spring, UNIT_EPS_POS, UNIT_EPS_VEL,
};
use crate::scale::px;
use crate::views::{AmbientView, cached_fill};
use gpui::{
    AnyView, BoxShadow, Context, Entity, Hsla, Render, Rgba, WeakEntity, Window, canvas, div, hsla,
    point, prelude::*,
};
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use timbre_client_kernel::{SmokedPalette, ThemeMode};

const TRANSPORT_BAR_HEIGHT_PX: f32 = 80.0;
const SHEET_SHADOW_CLEARANCE_PX: f32 = 44.0;
const BAR_CROSSOVER_PROGRESS: f32 = 0.10;
const CONTROLS_CROSSOVER_PROGRESS: f32 = 0.90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ChromePolarity {
    bar_dark: bool,
    controls_dark: bool,
}

/// Isolated root-level view animating the full-viewport Expand sheet without
/// rebuilding `TimbreApp` or the cached workspace panes underneath.
pub(crate) struct ExpandSheetView {
    app: WeakEntity<TimbreApp>,
    expand_ambient: Entity<AmbientView>,
    spring: Spring,
    target_open: bool,
    started: bool,
    polarity: ChromePolarity,
    unmount_pending: bool,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
}

impl ExpandSheetView {
    pub(crate) fn new(app: WeakEntity<TimbreApp>, expand_ambient: Entity<AmbientView>) -> Self {
        Self {
            app,
            expand_ambient,
            spring: Spring::new_with_params(
                0.0,
                Instant::now(),
                EXPAND_ENTER_OMEGA,
                UNIT_EPS_POS,
                UNIT_EPS_VEL,
            ),
            target_open: false,
            started: true,
            polarity: ChromePolarity::default(),
            unmount_pending: false,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Drive the sheet toward `open`, returning whether it should stay mounted.
    pub(crate) fn set_open(
        &mut self,
        open: bool,
        reduce_motion: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = Instant::now();
        if reduce_motion {
            self.target_open = open;
            self.started = true;
            self.polarity = ChromePolarity {
                bar_dark: open,
                controls_dark: open,
            };
            self.unmount_pending = false;
            self.spring.snap(if open { 1.0 } else { 0.0 }, now);
            cx.notify();
            return open;
        }
        if open {
            self.unmount_pending = false;
            let at_rest_closed =
                !self.target_open && (!self.started || self.spring.sample(now).0 <= UNIT_EPS_POS);
            if at_rest_closed {
                self.spring = Spring::new_with_params(
                    0.0,
                    now,
                    EXPAND_ENTER_OMEGA,
                    UNIT_EPS_POS,
                    UNIT_EPS_VEL,
                );
                self.started = false;
            } else {
                let _ = self
                    .spring
                    .retarget_with_omega(1.0, EXPAND_ENTER_OMEGA, now);
                self.started = true;
            }
            self.target_open = true;
            cx.notify();
            true
        } else {
            if !self.target_open && self.started && self.spring.sample(now).0 <= UNIT_EPS_POS {
                self.spring.snap(0.0, now);
                self.unmount_pending = false;
                return false;
            }
            if !self.started {
                // Closing before the first open frame painted: settle immediately.
                self.target_open = false;
                self.started = true;
                self.unmount_pending = false;
                self.spring.snap(0.0, now);
                cx.notify();
                return false;
            }
            self.target_open = false;
            self.unmount_pending = false;
            let _ = self.spring.retarget_with_omega(0.0, EXPAND_EXIT_OMEGA, now);
            cx.notify();
            true
        }
    }

    /// Immediately snap the sheet closed without animating (used on teardown/recovery).
    pub(crate) fn snap_closed(&mut self, cx: &mut Context<Self>) {
        self.target_open = false;
        self.started = true;
        self.polarity = ChromePolarity::default();
        self.unmount_pending = false;
        self.spring.snap(0.0, Instant::now());
        cx.notify();
    }

    fn advance_progress(&mut self, now: Instant) -> (f32, bool) {
        if !self.started && self.target_open {
            self.spring.snap(0.0, now);
            let _ = self
                .spring
                .retarget_with_omega(1.0, EXPAND_ENTER_OMEGA, now);
            self.started = true;
            return (0.0, false);
        }
        let (raw, _) = self.spring.sample(now);
        let done = self.spring.settled(now);
        let clamped = if done {
            self.spring.target()
        } else {
            raw.clamp(0.0, 1.0)
        };
        if done {
            self.spring.snap(clamped, now);
        }
        (clamped, done)
    }
    fn sync_polarity_and_unmount(&mut self, p: f32, settled: bool, cx: &mut Context<Self>) {
        let next_polarity = ChromePolarity {
            bar_dark: p >= BAR_CROSSOVER_PROGRESS,
            controls_dark: p >= CONTROLS_CROSSOVER_PROGRESS,
        };
        if next_polarity != self.polarity {
            self.polarity = next_polarity;
            let weak_app = self.app.clone();
            cx.defer(move |cx| {
                let _ = weak_app.update(cx, |app, cx| {
                    app.sync_expand_chrome_polarity(
                        next_polarity.bar_dark,
                        next_polarity.controls_dark,
                        cx,
                    );
                });
            });
        }

        if settled && !self.target_open && !self.unmount_pending {
            self.unmount_pending = true;
            let weak_app = self.app.clone();
            cx.defer(move |cx| {
                let _ = weak_app.update(cx, |app, cx| {
                    if !app.state.expand_open && app.state.expand_mounted {
                        app.state.expand_mounted = false;
                        app.state.expand_bar_dark = false;
                        app.state.expand_controls_dark = false;
                        app.sync_leaf_views(cx);
                        cx.notify();
                    }
                });
            });
        }
    }
}

impl Render for ExpandSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);

        let Some(app_entity) = self.app.upgrade() else {
            return div().size_0().into_any_element();
        };

        let (p, settled) = self.advance_progress(Instant::now());
        self.sync_polarity_and_unmount(p, settled, cx);

        let vp_h = crate::scale::design(window.viewport_size().height);
        let travel_h = (vp_h + SHEET_SHADOW_CLEARANCE_PX).max(240.0);
        let dy = (1.0 - p) * travel_h;
        let moving = !settled;

        let (expand_theme, expand_pal, overlay_content) = app_entity.update(cx, |app, cx| {
            let (theme, pal) = app.expand_theme_and_palette(cx);
            let content = app.render_expand_overlay(window, cx).into_any_element();
            (theme, pal, content)
        });

        let opaque_base = expand_opaque_base(expand_theme, expand_pal);
        let mut sheet_bg = div()
            .id("expand-sheet-surface")
            .occlude()
            .absolute()
            .left_0()
            .right_0()
            .top(px(dy))
            .h_full()
            .bg(opaque_base);

        if moving {
            sheet_bg = sheet_bg.shadow(vec![BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.42),
                offset: point(px(0.0), px(-8.0)),
                blur_radius: px(28.0),
                spread_radius: px(0.0),
                inset: false,
            }]);
        }

        sheet_bg = sheet_bg
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(AnyView::from(self.expand_ambient.clone()).cached(cached_fill())),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(expand_backdrop(expand_theme, expand_pal)),
            );

        // Clip Expand's focal cover and metadata strictly above the 80px
        // transport bar so the artwork emerges cleanly out of the bar edge
        // without sliding behind the Play button or scrubber during flight.
        let sheet_content = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(px(TRANSPORT_BAR_HEIGHT_PX))
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .size_full()
                    .top(px(dy))
                    .child(overlay_content),
            );

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(sheet_bg)
            .child(sheet_content);

        if moving {
            root = root.child(
                canvas(
                    |_, _, _| {},
                    |_, (), window, _| {
                        window.request_animation_frame();
                    },
                )
                .absolute()
                .size_0(),
            );
        }

        root.into_any_element()
    }
}

fn expand_opaque_base(theme: ThemeMode, pal: Option<SmokedPalette>) -> Hsla {
    if theme == ThemeMode::Light && pal.is_none() {
        Rgba {
            r: 245.0 / 255.0,
            g: 246.0 / 255.0,
            b: 250.0 / 255.0,
            a: 1.0,
        }
        .into()
    } else {
        Rgba {
            r: 10.0 / 255.0,
            g: 10.0 / 255.0,
            b: 12.0 / 255.0,
            a: 1.0,
        }
        .into()
    }
}
