//! Root-level spring-driven accent rail leaves (`RailView`) for the vertical
//! `3x16` sidebar active pill and the horizontal `16x2` right-drawer tab
//! underline. Placed as siblings of cached panes so gliding never invalidates
//! `SidebarPaneView` or `DrawerPaneView`.

use crate::app::motion::{
    SIDEBAR_INDICATOR_HEIGHT_PX, Spring, TEXT_TAB_UNDERLINE_WIDTH_PX, sidebar_indicator_center_px,
};
use gpui::{
    App, Bounds, Context, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Length, Pixels, Render, SharedString, Style, Window, fill, point, px,
    size,
};
use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use timbre_client_core::RightTab;

/// Slot-relative anchor offset probed from the sidebar primary nav list.
/// Stored relative to the sidebar pane origin so window moves/resizes stay exact.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SidebarNavProbe {
    pub(crate) valid: bool,
    pub(crate) pane_origin_x: f32,
    pub(crate) pane_origin_y: f32,
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
}

/// Slot-relative tab underline centers and Y offset probed from the drawer tabs.
/// Stored relative to the drawer pane origin so window resizes never drift.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DrawerTabProbe {
    pub(crate) valid: bool,
    pub(crate) pane_origin_x: f32,
    pub(crate) pane_origin_y: f32,
    pub(crate) queue_local_x: f32,
    pub(crate) lyrics_local_x: f32,
    pub(crate) underline_local_y: f32,
}

impl DrawerTabProbe {
    pub(crate) fn local_center_for(self, tab: RightTab) -> f32 {
        match tab {
            RightTab::Queue => self.queue_local_x,
            RightTab::Lyrics => self.lyrics_local_x,
        }
    }
}

/// Geometry source for a [`RailView`].
#[derive(Clone)]
pub(crate) enum RailAnchor {
    Sidebar(Rc<Cell<SidebarNavProbe>>),
    Drawer(Rc<Cell<DrawerTabProbe>>),
}

/// Isolated root-level view painting one critically damped accent rail quad.
pub(crate) struct RailView {
    id: SharedString,
    anchor: RailAnchor,
    spring: Spring,
    visible: bool,
    drawer_tab: RightTab,
    drawer_synced: bool,
    color: Hsla,
    reduce_motion: bool,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
}

impl RailView {
    pub(crate) fn new_sidebar(
        anchor: Rc<Cell<SidebarNavProbe>>,
        initial_row: Option<usize>,
        color: Hsla,
        reduce_motion: bool,
    ) -> Self {
        let now = Instant::now();
        let initial_y = initial_row.map_or(0.0, sidebar_indicator_center_px);
        Self {
            id: SharedString::new_static("sidebar-rail"),
            anchor: RailAnchor::Sidebar(anchor),
            spring: Spring::new_at(initial_y, now),
            visible: initial_row.is_some(),
            drawer_tab: RightTab::Queue,
            drawer_synced: false,
            color,
            reduce_motion,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(crate) fn new_drawer(
        anchor: Rc<Cell<DrawerTabProbe>>,
        initial_tab: RightTab,
        color: Hsla,
        reduce_motion: bool,
    ) -> Self {
        Self {
            id: SharedString::new_static("drawer-rail"),
            anchor: RailAnchor::Drawer(anchor),
            spring: Spring::new_at(0.0, Instant::now()),
            visible: true,
            drawer_tab: initial_tab,
            drawer_synced: false,
            color,
            reduce_motion,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    /// Update accent color and reduced-motion flag, notifying only on change.
    pub(crate) fn set_style(&mut self, color: Hsla, reduce_motion: bool, cx: &mut Context<Self>) {
        if self.color == color && self.reduce_motion == reduce_motion {
            return;
        }
        self.color = color;
        self.reduce_motion = reduce_motion;
        if reduce_motion {
            self.spring.snap(self.spring.target(), Instant::now());
        }
        cx.notify();
    }

    /// Retarget or hide the vertical sidebar active pill.
    pub(crate) fn set_sidebar_row(
        &mut self,
        row: Option<usize>,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = row else {
            if self.visible {
                self.visible = false;
                cx.notify();
            }
            return;
        };
        let target = sidebar_indicator_center_px(idx);
        if !self.visible || self.reduce_motion {
            self.visible = true;
            self.spring.snap(target, now);
            cx.notify();
        } else if self.spring.retarget(target, now) {
            cx.notify();
        }
    }

    /// Retarget the horizontal drawer underline to `tab`, snapping when opening
    /// from closed or when reduced motion is enabled.
    pub(crate) fn set_drawer_tab(
        &mut self,
        tab: RightTab,
        snap_now: bool,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        let prev_tab = self.drawer_tab;
        self.drawer_tab = tab;
        if snap_now || self.reduce_motion {
            if let RailAnchor::Drawer(ref cell) = self.anchor {
                let probe = cell.get();
                if probe.valid {
                    self.spring.snap(probe.local_center_for(tab), now);
                    self.drawer_synced = true;
                    cx.notify();
                    return;
                }
            }
            self.drawer_synced = false;
            cx.notify();
            return;
        }
        if let RailAnchor::Drawer(ref cell) = self.anchor {
            let probe = cell.get();
            if probe.valid {
                if !self.drawer_synced {
                    self.spring.snap(probe.local_center_for(prev_tab), now);
                    self.drawer_synced = true;
                }
                let target = probe.local_center_for(tab);
                if self.spring.retarget(target, now) {
                    cx.notify();
                }
                return;
            }
        }
        self.drawer_synced = false;
        cx.notify();
    }
}

impl Render for RailView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);
        if !self.visible {
            return RailElement::hidden(self.id.clone());
        }
        let now = Instant::now();
        if let RailAnchor::Drawer(ref cell) = self.anchor {
            let probe = cell.get();
            if probe.valid {
                let target = probe.local_center_for(self.drawer_tab);
                if !self.drawer_synced || self.reduce_motion {
                    self.spring.snap(target, now);
                    self.drawer_synced = true;
                } else if (self.spring.target() - target).abs() > 0.5 {
                    self.spring.retarget(target, now);
                }
            }
        }
        let (pos, _) = self.spring.sample(now);
        let settled = self.spring.settled(now);
        if settled {
            self.spring.snap(self.spring.target(), now);
        }
        RailElement {
            id: self.id.clone().into(),
            anchor: Some(self.anchor.clone()),
            pos,
            color: self.color,
            keep_animating: !settled && !self.reduce_motion,
            drawer_tab: self.drawer_tab,
            drawer_synced: self.drawer_synced,
        }
    }
}

struct RailElement {
    id: ElementId,
    anchor: Option<RailAnchor>,
    pos: f32,
    color: Hsla,
    keep_animating: bool,
    drawer_tab: RightTab,
    drawer_synced: bool,
}

impl RailElement {
    fn hidden(id: SharedString) -> Self {
        Self {
            id: id.into(),
            anchor: None,
            pos: 0.0,
            color: gpui::transparent_black(),
            keep_animating: false,
            drawer_tab: RightTab::Queue,
            drawer_synced: false,
        }
    }
}

impl IntoElement for RailElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RailElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = Length::Definite(gpui::relative(1.0));
        style.size.height = Length::Definite(gpui::relative(1.0));
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(anchor) = &self.anchor else {
            return;
        };
        let slot_x = f32::from(bounds.origin.x);
        let slot_y = f32::from(bounds.origin.y);
        match anchor {
            RailAnchor::Sidebar(cell) => {
                let probe = cell.get();
                if !probe.valid {
                    return;
                }
                let pill = Bounds {
                    origin: point(
                        px(slot_x + probe.local_x + 4.0),
                        px(slot_y + probe.local_y + self.pos - SIDEBAR_INDICATOR_HEIGHT_PX * 0.5),
                    ),
                    size: size(px(3.0), px(SIDEBAR_INDICATOR_HEIGHT_PX)),
                };
                window.paint_quad(fill(pill, self.color).corner_radii(Corners::all(px(2.0))));
            }
            RailAnchor::Drawer(cell) => {
                let probe = cell.get();
                if !probe.valid {
                    return;
                }
                // On Frame 0 before `drawer_synced` latches in render, read the
                // freshly prepainted tab center directly so the underline never skips.
                let local_x = if self.drawer_synced {
                    self.pos
                } else {
                    probe.local_center_for(self.drawer_tab)
                };
                let underline = Bounds {
                    origin: point(
                        px(slot_x + local_x - TEXT_TAB_UNDERLINE_WIDTH_PX * 0.5),
                        px(slot_y + probe.underline_local_y),
                    ),
                    size: size(px(TEXT_TAB_UNDERLINE_WIDTH_PX), px(2.0)),
                };
                window.paint_quad(fill(underline, self.color).corner_radii(Corners::all(px(1.0))));
            }
        }
        if self.keep_animating {
            window.request_animation_frame();
        }
    }
}
