//! The Song background must not upload a new atlas image while it only drifts:
//! under gpui 0.2.2 each upload during steady playback let the next cover pin a
//! whole atlas texture.

use std::time::{Duration, Instant};

use gpui::{Bounds, point, px, size};
use timbre_client_core::{AmbientField, target_palette};
use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};
use timbre_ui_gpui::ambient_cadence::{
    AMBIENT_DRIFT_INTERVAL, AMBIENT_LAYOUT_SECS, AMBIENT_TRANSITION_INTERVAL, ambient_next_repaint,
    drift_bounds, should_refresh_frame,
};
use timbre_ui_gpui::ambient_element::{step_ambient_field, stops_converged};

fn palette(seed: u8) -> SmokedPalette {
    SmokedPalette {
        stops: [
            Rgb::new(seed, 40, 200),
            Rgb::new(200, seed, 60),
            Rgb::new(30, 180, seed),
        ],
    }
}

#[test]
fn settled_drift_repaints_without_uploading() {
    let start = Instant::now();
    let mut now = start;
    let last_upload = Some(start);
    let mut repaints = 0;
    let mut uploads = 0;
    while now < start + Duration::from_secs(60) {
        let elapsed = now.saturating_duration_since(start);
        if should_refresh_frame(elapsed, false, false) {
            uploads += 1;
        }
        repaints += 1;
        let Some(due) = ambient_next_repaint(now, last_upload, true, true) else {
            break;
        };
        now = due;
    }
    assert_eq!(uploads, 0);
    assert_eq!(repaints, 600);
    assert_eq!(
        ambient_next_repaint(start, last_upload, true, true),
        Some(start + AMBIENT_DRIFT_INTERVAL)
    );
    assert_eq!(ambient_next_repaint(start, last_upload, false, true), None);
}

#[test]
fn palette_crossfade_uploads_a_bounded_number_of_frames() {
    let from = palette(20);
    let to = palette(230);
    let mut field = AmbientField::new();
    field.snap_to(ThemeMode::Song, Some(from));
    let target = target_palette(ThemeMode::Song, Some(to));
    let dt = AMBIENT_TRANSITION_INTERVAL.as_secs_f32();
    let mut uploads = 0;
    while !stops_converged(field.current_stops(), target) {
        assert!(should_refresh_frame(
            AMBIENT_TRANSITION_INTERVAL,
            false,
            true
        ));
        let _ = step_ambient_field(
            &mut field,
            ThemeMode::Song,
            Some(from),
            ThemeMode::Song,
            Some(to),
            false,
            AMBIENT_LAYOUT_SECS,
            dt,
            255,
        );
        uploads += 1;
        assert!(uploads <= 40, "crossfade never settled");
    }
    // A crossfade, not a snap, and done within about four seconds.
    assert!(uploads >= 4, "{uploads}");
    assert!(uploads <= 32, "{uploads}");
}

#[test]
fn drifted_image_always_covers_the_window() {
    let window = Bounds {
        origin: point(px(-10.0), px(-10.0)),
        size: size(px(3460.0), px(1460.0)),
    };
    let mut secs = 0.0_f32;
    while secs < 600.0 {
        let moved = drift_bounds(window, secs);
        assert!(moved.origin.x <= window.origin.x);
        assert!(moved.origin.y <= window.origin.y);
        assert!(moved.origin.x + moved.size.width >= window.origin.x + window.size.width);
        assert!(moved.origin.y + moved.size.height >= window.origin.y + window.size.height);
        secs += 0.25;
    }
    assert_ne!(
        drift_bounds(window, 0.0).origin,
        drift_bounds(window, 20.0).origin
    );
}
