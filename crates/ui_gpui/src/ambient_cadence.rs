//! When the ambient background renders a new field and how it drifts between
//! renders.
//!
//! gpui 0.2.2 returns sprite-atlas space only once a whole texture is empty, and
//! new cover art lands in the newest texture. A background that uploaded a fresh
//! image every frame kept that texture churning, so every track's cover pinned
//! another 4 MiB texture. The field is rendered only while its colors move to a
//! new palette; the settled image drifts by moving its bounds.

use gpui::{Bounds, Pixels, point, size};
use std::time::{Duration, Instant};
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Shortest gap between field uploads while colors crossfade to a new palette.
pub const AMBIENT_TRANSITION_INTERVAL: Duration = Duration::from_millis(125);

/// Gap between repaints that only move the settled image.
pub const AMBIENT_DRIFT_INTERVAL: Duration = Duration::from_millis(100);

/// Blob layout time for every rendered field. A fixed layout keeps the next
/// crossfade from jumping to wherever a running clock would have put the blobs.
pub const AMBIENT_LAYOUT_SECS: f32 = 0.0;

/// Largest drift offset per axis, as a fraction of the painted size.
const DRIFT_AMPLITUDE: f32 = 0.03;

/// Returns `true` when this paint must render and upload a new field.
pub fn should_refresh_frame(elapsed: Duration, dirty: bool, transitioning: bool) -> bool {
    dirty || (transitioning && elapsed >= AMBIENT_TRANSITION_INTERVAL)
}

/// Next ambient repaint deadline, or `None` once colors settled and drift is off.
pub fn ambient_next_repaint(
    now: Instant,
    last_upload: Option<Instant>,
    animate: bool,
    converged: bool,
) -> Option<Instant> {
    if !converged {
        Some(last_upload.unwrap_or(now) + AMBIENT_TRANSITION_INTERVAL)
    } else if animate {
        Some(now + AMBIENT_DRIFT_INTERVAL)
    } else {
        None
    }
}

/// Grows `bounds` by the drift amplitude and moves it along a slow Lissajous
/// path, so the image covers `bounds` at every phase.
pub fn drift_bounds(bounds: Bounds<Pixels>, drift_secs: f32) -> Bounds<Pixels> {
    let margin_x = bounds.size.width * DRIFT_AMPLITUDE;
    let margin_y = bounds.size.height * DRIFT_AMPLITUDE;
    let shift_x = margin_x * (drift_secs * 0.07).sin();
    let shift_y = margin_y * (drift_secs * 0.053 + 1.1).cos();
    Bounds {
        origin: point(
            bounds.origin.x - margin_x + shift_x,
            bounds.origin.y - margin_y + shift_y,
        ),
        size: size(
            bounds.size.width + margin_x * 2.0,
            bounds.size.height + margin_y * 2.0,
        ),
    }
}

/// Returns `true` when an ambient transition must snap immediately (any theme
/// mode switch, or any palette switch while reduced motion is active).
pub fn should_snap_ambient(
    last_theme: ThemeMode,
    last_palette: Option<SmokedPalette>,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    snap_palette: bool,
) -> bool {
    last_theme != theme || (snap_palette && last_palette != song_palette)
}

/// Returns `true` when `current` stops are within 0.75 RGB units of `target`.
pub fn stops_converged(current: [[f32; 3]; 3], target: SmokedPalette) -> bool {
    current.iter().zip(target.stops.iter()).all(|(cur, tgt)| {
        (cur[0] - f32::from(tgt.r)).abs() < 0.75
            && (cur[1] - f32::from(tgt.g)).abs() < 0.75
            && (cur[2] - f32::from(tgt.b)).abs() < 0.75
    })
}
