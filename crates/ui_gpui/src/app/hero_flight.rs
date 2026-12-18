//! Shared-element album cover flight (`HeroFlightView`) animating the clicked
//! gallery/search album cover seamlessly into the `232x232` `Album Detail` hero
//! slot with zero Frame-0 jump, zero double-cover, and pixel-identical handoff.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::{CoverShadow, render_cover_box_with_shadow_scale};
use crate::app::motion::{STAGE_ALBUM_OPEN_OMEGA, Spring, UNIT_EPS_POS, UNIT_EPS_VEL};
use crate::app::state::AppViewState;
use crate::scale::px;
use gpui::{Bounds, Context, Pixels, Render, WeakEntity, Window, canvas, div, prelude::*};
use std::cell::Cell;
use std::rc::Rc;
#[cfg(all(test, feature = "spike"))]
use std::sync::Arc;
#[cfg(all(test, feature = "spike"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use timbre_client_kernel::{Album, AlbumId, ArtId};

const MAX_PROBE_WAIT: Duration = Duration::from_millis(600);

/// Window-space origin of the inner content card written by `StagePaneView`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StageOriginProbe {
    pub(crate) valid: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// Window-space destination rect of the `Album Detail` `232x232` cover spacer,
/// stamped with `route_gen` so probes from an earlier visit are never reused.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DetailCoverProbe {
    pub(crate) route_gen: u64,
    pub(crate) valid: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) size: f32,
}

/// Active shared-element album cover flight state stored in `AppViewState`.
#[derive(Clone, Debug)]
pub struct HeroFlightState {
    /// Target album id being opened (also hides the static detail cover box).
    pub album_id: AlbumId,
    /// Album title for coverless fallback rendering.
    pub album_name: String,
    /// Optional artwork id resolved via `ArtSize::Hero` (with `Thumb` fallback).
    pub art_id: Option<ArtId>,
    /// Route generation matching `DetailCoverProbe::route_gen`.
    pub route_gen: u64,
    /// Source cover window-space left edge in logical pixels.
    pub src_x: f32,
    /// Source cover window-space top edge in logical pixels.
    pub src_y: f32,
    /// Source cover square edge length in logical pixels.
    pub src_size: f32,
    /// Source corner radius in logical pixels (`8px` for gallery cards).
    pub src_radius: f32,
    /// Critically damped `0..=1` flight progress spring.
    spring: Spring,
    /// Latched on the overlay's first render so click-to-frame delay never skips frame 0.
    started_at: Option<Instant>,
    /// Ensures the settle-handoff `cx.defer` is scheduled at most once.
    handoff_pending: bool,
}

impl HeroFlightState {
    /// Construct a new flight starting at `src_bounds` (captured from the clicked card).
    pub fn new(
        album_id: AlbumId,
        album_name: String,
        art_id: Option<ArtId>,
        route_gen: u64,
        src_bounds: Bounds<Pixels>,
        src_radius: f32,
    ) -> Self {
        let now = Instant::now();
        let src_w = crate::scale::design(src_bounds.size.width).max(32.0);
        let src_h = crate::scale::design(src_bounds.size.height).max(32.0);
        Self {
            album_id,
            album_name,
            art_id,
            route_gen,
            src_x: crate::scale::design(src_bounds.origin.x),
            src_y: crate::scale::design(src_bounds.origin.y),
            src_size: src_w.min(src_h),
            src_radius,
            spring: Spring::new_with_params(
                0.0,
                now,
                STAGE_ALBUM_OPEN_OMEGA,
                UNIT_EPS_POS,
                UNIT_EPS_VEL,
            ),
            started_at: None,
            handoff_pending: false,
        }
    }

    fn sample(&mut self, now: Instant, dst_ready: bool) -> (f32, bool) {
        let Some(t0) = self.started_at else {
            self.spring.snap(0.0, now);
            let _ = self.spring.retarget(1.0, now);
            self.started_at = Some(now);
            return (0.0, false);
        };
        let (p, _) = self.spring.sample(now);
        let spring_done = self.spring.settled(now);
        let timed_out = now.saturating_duration_since(t0) >= MAX_PROBE_WAIT;
        let settled = spring_done && (dst_ready || timed_out);
        (if settled { 1.0 } else { p.clamp(0.0, 1.0) }, settled)
    }
}

/// Root-sibling overlay inside `content_surface` painting the flying cover.
pub(crate) struct HeroFlightView {
    app: WeakEntity<TimbreApp>,
    stage_origin: Rc<Cell<StageOriginProbe>>,
    detail_probe: Rc<Cell<DetailCoverProbe>>,
    #[cfg(all(test, feature = "spike"))]
    renders: Arc<AtomicU64>,
}

struct FlightFrame {
    album_id: AlbumId,
    album_name: String,
    route_gen: u64,
    src_x: f32,
    src_y: f32,
    src_size: f32,
    src_radius: f32,
    p: f32,
    settled: bool,
    schedule_handoff: bool,
    art: Option<std::sync::Arc<gpui::RenderImage>>,
    theme: timbre_client_kernel::ThemeMode,
    tokens: crate::theme::ThemeTokens,
}

impl HeroFlightView {
    pub(crate) fn new(
        app: WeakEntity<TimbreApp>,
        stage_origin: Rc<Cell<StageOriginProbe>>,
        detail_probe: Rc<Cell<DetailCoverProbe>>,
    ) -> Self {
        Self {
            app,
            stage_origin,
            detail_probe,
            #[cfg(all(test, feature = "spike"))]
            renders: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(all(test, feature = "spike"))]
    pub(crate) fn render_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.renders)
    }

    fn sample_frame(
        &self,
        now: Instant,
        detail_probe: DetailCoverProbe,
        cx: &mut Context<Self>,
    ) -> Option<FlightFrame> {
        let app_entity = self.app.upgrade()?;
        app_entity.update(cx, |app, cx| {
            let (
                album_id,
                album_name,
                art_id,
                route_gen,
                src_x,
                src_y,
                src_size,
                src_radius,
                p,
                settled,
                schedule_handoff,
            ) = {
                let flight = app.state.hero_flight.as_mut()?;
                let dst_ready = detail_probe.valid && detail_probe.route_gen == flight.route_gen;
                let (p, settled) = flight.sample(now, dst_ready);
                let schedule_handoff = settled && !flight.handoff_pending;
                if schedule_handoff {
                    flight.handoff_pending = true;
                }
                (
                    flight.album_id.clone(),
                    flight.album_name.clone(),
                    flight.art_id.clone(),
                    flight.route_gen,
                    flight.src_x,
                    flight.src_y,
                    flight.src_size,
                    flight.src_radius,
                    p,
                    settled,
                    schedule_handoff,
                )
            };
            let art = app.cover_image(art_id.as_ref(), ArtSize::Hero, cx);
            let tokens = app.theme_tokens(cx);
            let theme = app.state.theme;
            Some(FlightFrame {
                album_id,
                album_name,
                route_gen,
                src_x,
                src_y,
                src_size,
                src_radius,
                p,
                settled,
                schedule_handoff,
                art,
                theme,
                tokens,
            })
        })
    }
}

impl Render for HeroFlightView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "spike"))]
        self.renders.fetch_add(1, Ordering::Relaxed);

        let detail_probe = self.detail_probe.get();
        let Some(frame) = self.sample_frame(Instant::now(), detail_probe, cx) else {
            return div().size_0().into_any_element();
        };

        if frame.schedule_handoff {
            let route_gen = frame.route_gen;
            let weak_app = self.app.clone();
            let weak_self = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak_app.update(cx, |app, cx| {
                    if app
                        .state
                        .hero_flight
                        .as_ref()
                        .is_some_and(|f| f.route_gen == route_gen)
                    {
                        app.state.hero_flight = None;
                        cx.notify();
                    }
                });
                let _ = weak_self.update(cx, |_, cx| cx.notify());
            });
        }

        let origin = self.stage_origin.get();
        if !origin.valid {
            let mut empty = div().size_0();
            if !frame.settled {
                empty = empty.child(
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
            return empty.into_any_element();
        }

        let local_src_x = frame.src_x - origin.x;
        let local_src_y = frame.src_y - origin.y;
        let (local_dst_x, local_dst_y, dst_size) =
            if detail_probe.valid && detail_probe.route_gen == frame.route_gen {
                (
                    detail_probe.x - origin.x,
                    detail_probe.y - origin.y,
                    detail_probe.size.max(32.0),
                )
            } else {
                (local_src_x, local_src_y, frame.src_size)
            };

        let cur_x = lerp(local_src_x, local_dst_x, frame.p);
        let cur_y = lerp(local_src_y, local_dst_y, frame.p);
        let cur_size = lerp(frame.src_size, dst_size, frame.p);
        let cur_radius = lerp(frame.src_radius, 10.0, frame.p);

        let cover = render_cover_box_with_shadow_scale(
            frame.art,
            frame.album_id.as_str(),
            &frame.album_name,
            cur_size,
            cur_radius,
            CoverShadow::Detail,
            frame.p,
            frame.theme,
            &frame.tokens,
        );

        let mut layer = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(div().absolute().left(px(cur_x)).top(px(cur_y)).child(cover));

        if !frame.settled {
            layer = layer.child(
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

        layer.into_any_element()
    }
}

/// Locate metadata for `id` across mirrored albums, favorites, recents,
/// search hits, and artist detail so hero flight works from any album card.
pub(crate) fn find_known_album<'a>(state: &'a AppViewState, id: &AlbumId) -> Option<&'a Album> {
    state
        .catalog
        .albums
        .iter()
        .find(|a| &a.id == id)
        .or_else(|| state.catalog.favorite_albums.iter().find(|a| &a.id == id))
        .or_else(|| state.catalog.recent_albums.iter().find(|a| &a.id == id))
        .or_else(|| {
            state
                .catalog
                .cached_search
                .as_ref()
                .and_then(|c| c.albums.iter().find(|a| &a.id == id))
        })
        .or_else(|| {
            state
                .selected_artist
                .value()
                .and_then(|(d, _)| d.albums.items.iter().find(|a| &a.id == id))
        })
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
