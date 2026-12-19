//! Pointer and wheel interaction state (`ManualScrollState`) for
//! `SpringLyricsElement`: click-to-seek and temporary manual wheel override.

use crate::app::motion::{LYRICS_INTRO, ease_out_cubic};
use crate::lyrics_paint::resolve_clicked_timestamp;
use crate::scale::px;
use crate::scrubber_element::SeekCallback;
use gpui::{
    DispatchPhase, EntityId, Hitbox, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollEvent,
    Window,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use timbre_client_kernel::PlaybackClock;

const MANUAL_SCROLL_RESUME_MS: u64 = 4_000;

/// What the last paint of a lyrics element showed, for live GPUI tests.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct LyricsProbe {
    pub(crate) bounds: std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>,
    pub(crate) scroll_y: std::cell::Cell<f32>,
    pub(crate) paints: std::cell::Cell<u32>,
}

#[cfg(test)]
impl LyricsProbe {
    pub(crate) fn record(probe: Option<&Self>, bounds: gpui::Bounds<gpui::Pixels>, scroll_y: f32) {
        if let Some(probe) = probe {
            probe.bounds.set(Some(bounds));
            probe.scroll_y.set(scroll_y);
            probe.paints.set(probe.paints.get() + 1);
        }
    }
}

pub(crate) struct ManualScrollState {
    pub(crate) offset_bits: AtomicU32,
    pub(crate) active: AtomicBool,
    pub(crate) last_scroll_ms: AtomicU64,
    pub(crate) max_scroll_bits: AtomicU32,
    pub(crate) hovered: AtomicBool,
}

impl ManualScrollState {
    pub(crate) fn new() -> Self {
        Self {
            offset_bits: AtomicU32::new(0),
            active: AtomicBool::new(false),
            last_scroll_ms: AtomicU64::new(0),
            max_scroll_bits: AtomicU32::new(0),
            hovered: AtomicBool::new(false),
        }
    }

    pub(crate) fn reset(&self) {
        self.offset_bits.store(0, Ordering::Release);
        self.active.store(false, Ordering::Release);
        self.last_scroll_ms.store(0, Ordering::Release);
    }

    pub(crate) fn load_f32(slot: &AtomicU32) -> f32 {
        let val = f32::from_bits(slot.load(Ordering::Acquire));
        if val.is_finite() { val } else { 0.0 }
    }

    pub(crate) fn store_f32(slot: &AtomicU32, val: f32) {
        let safe = if val.is_finite() { val } else { 0.0 };
        slot.store(safe.to_bits(), Ordering::Release);
    }
}

pub(crate) fn manual_scroll_remaining_ms(manual: &ManualScrollState, synced: bool) -> Option<u64> {
    if !synced || !manual.active.load(Ordering::Acquire) {
        return None;
    }
    let since = unix_now_ms().saturating_sub(manual.last_scroll_ms.load(Ordering::Acquire));
    if since < MANUAL_SCROLL_RESUME_MS {
        Some(MANUAL_SCROLL_RESUME_MS - since)
    } else {
        manual.active.store(false, Ordering::Release);
        None
    }
}

pub(crate) fn is_manual_scroll_active(manual: &ManualScrollState, synced: bool) -> bool {
    if !synced {
        return true;
    }
    manual_scroll_remaining_ms(manual, true).is_some()
}

#[expect(
    clippy::too_many_arguments,
    reason = "lyrics pointer listeners need view id, hitbox, click targets, scroll state, clock, callback, and line height"
)]
pub(crate) fn register_lyrics_listeners(
    window: &mut Window,
    view_id: EntityId,
    hitbox: Hitbox,
    hit_targets: Vec<(u64, f32, f32)>,
    manual_scroll: Arc<ManualScrollState>,
    seek_clock: Arc<PlaybackClock>,
    seek_cb: Option<SeekCallback>,
    line_height_px: f32,
) {
    let wheel_hitbox = hitbox.clone();
    let wheel_scroll = Arc::clone(&manual_scroll);
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        #[cfg(test)]
        if phase == DispatchPhase::Bubble {
            wheel_trace::seen(event, wheel_hitbox.is_hovered(window));
        }
        if phase != DispatchPhase::Bubble || !wheel_hitbox.is_hovered(window) {
            return;
        }
        let delta_y = crate::scale::design(event.delta.pixel_delta(px(line_height_px)).y);
        if !delta_y.is_finite() || delta_y.abs() < 0.01 {
            return;
        }
        let max_scroll = ManualScrollState::load_f32(&wheel_scroll.max_scroll_bits).max(0.0);
        let cur = ManualScrollState::load_f32(&wheel_scroll.offset_bits);
        ManualScrollState::store_f32(
            &wheel_scroll.offset_bits,
            (cur - delta_y).clamp(0.0, max_scroll),
        );
        wheel_scroll.active.store(true, Ordering::Release);
        wheel_scroll
            .last_scroll_ms
            .store(unix_now_ms(), Ordering::Release);
        cx.stop_propagation();
        cx.notify(view_id);
    });

    let hover_hitbox = hitbox.clone();
    let hover_state = Arc::clone(&manual_scroll);
    window.on_mouse_event(move |_event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let now_hovered = hover_hitbox.is_hovered(window);
        let prev = hover_state.hovered.swap(now_hovered, Ordering::AcqRel);
        if prev != now_hovered {
            cx.notify(view_id);
        }
    });

    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitbox.is_hovered(window)
        {
            return;
        }
        if let Some(start_ms) =
            resolve_clicked_timestamp(&hit_targets, crate::scale::design(event.position.y))
        {
            manual_scroll.active.store(false, Ordering::Release);
            if let Some(cb) = &seek_cb {
                cb(start_ms, cx);
            } else {
                seek_clock.seek_ms(start_ms);
            }
            cx.notify(view_id);
        }
    });
}

/// Glyph alpha of the lyrics fade-in at `now` and whether it is still running.
pub fn lyrics_intro_alpha(
    started: Option<Instant>,
    reduce_motion: bool,
    now: Instant,
) -> (f32, bool) {
    if reduce_motion {
        return (1.0, false);
    }
    let Some(t0) = started else {
        return (1.0, false);
    };
    let elapsed = now.saturating_duration_since(t0);
    if elapsed >= LYRICS_INTRO {
        return (1.0, false);
    }
    (
        ease_out_cubic(elapsed.as_secs_f32() / LYRICS_INTRO.as_secs_f32()),
        true,
    )
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
pub(crate) mod wheel_trace {
    use gpui::ScrollEvent;
    use std::sync::Mutex;

    pub(crate) static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub(crate) fn seen(event: &ScrollEvent, hovered: bool) {
        if let Ok(mut log) = LOG.lock() {
            log.push(format!(
                "at {:?} delta {:?} shift {} hovered {hovered}",
                event.position, event.delta, event.modifiers.shift
            ));
        }
    }
}
