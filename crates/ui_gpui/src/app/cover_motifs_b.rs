//! Remaining five deterministic Swiss / Dieter Rams architectural motifs
//! (motifs 5..=9): Bauhaus split, twin crescent rings, stepped acoustic terraces,
//! radial aperture spokes, and precision technical reticle.

use crate::app::cover_art::{SleeveColors, SleeveSpec};
use crate::app::cover_motifs::stroke_circle;
use gpui::{Bounds, PathBuilder, Window, fill, point, px, size};
use std::f32::consts::TAU;

pub(crate) fn paint_sleeve_motif_extra(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    match spec.motif {
        5 => paint_bauhaus_split(ox, oy, width, height, spec, colors, window),
        6 => paint_twin_crescents(ox, oy, width, height, spec, colors, window),
        7 => paint_stepped_terraces(ox, oy, width, height, spec, colors, window),
        8 => paint_radial_aperture(ox, oy, width, height, spec, colors, window),
        _ => paint_technical_reticle(ox, oy, width, height, spec, colors, window),
    }
}

fn paint_bauhaus_split(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let pad = width * 0.14;
    let radius = (width.min(height) - pad * 2.0) * 0.42;
    let cx = ox + width * 0.56;
    let cy = oy + height * 0.42;

    let mut fill_path = PathBuilder::fill();
    if spec.variant.is_multiple_of(2) {
        fill_path.move_to(point(px(cx - radius), px(cy)));
        fill_path.arc_to(
            point(px(radius), px(radius)),
            px(0.0),
            false,
            true,
            point(px(cx + radius), px(cy)),
        );
        fill_path.close();
    } else {
        fill_path.move_to(point(px(cx), px(cy - radius)));
        fill_path.arc_to(
            point(px(radius), px(radius)),
            px(0.0),
            false,
            true,
            point(px(cx), px(cy + radius)),
        );
        fill_path.close();
    }
    if let Ok(path) = fill_path.build() {
        window.paint_path(path, colors.accent);
    }

    stroke_circle(
        cx,
        cy,
        radius,
        (width * 0.015).clamp(0.9, 1.5),
        colors.hairline,
        window,
    );
    window.paint_quad(fill(
        Bounds {
            origin: point(px(ox + pad), px(cy)),
            size: size(px(width - pad * 2.0), px(1.0)),
        },
        colors.hairline,
    ));
}

fn paint_twin_crescents(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let side = width.min(height);
    let r = side * 0.25;
    let shift = side * 0.11;
    let stroke_w = (side * 0.016).clamp(0.9, 1.6);
    let cy = oy + height * 0.42;
    let left_cx = ox + width * 0.50 - shift;
    let right_cx = ox + width * 0.50 + shift;

    stroke_circle(left_cx, cy, r, stroke_w, colors.hairline, window);
    stroke_circle(
        right_cx,
        cy,
        r * 0.86,
        stroke_w * 1.15,
        colors.accent,
        window,
    );

    let mark_x = if spec.variant.is_multiple_of(2) {
        right_cx
    } else {
        left_cx
    };
    let dot = (side * 0.065).clamp(2.2, 6.5);
    window.paint_quad(fill(
        Bounds {
            origin: point(px(mark_x - dot * 0.5), px(cy - dot * 0.5)),
            size: size(px(dot), px(dot)),
        },
        colors.ink.opacity(0.60),
    ));
}

fn paint_stepped_terraces(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let pad_x = width * 0.15;
    let bar_h = (height * 0.075).clamp(2.5, 9.0);
    let step_y = height * 0.125;
    let max_w = width - pad_x * 2.0;

    for row in 0_u8..4 {
        let idx = usize::from(row);
        let frac = 0.92 - f32::from(row) * 0.16;
        let bar_w = max_w * frac;
        let align_right = (usize::from(spec.variant) + idx).is_multiple_of(2);
        let x = if align_right {
            ox + width - pad_x - bar_w
        } else {
            ox + pad_x
        };
        let y = oy + height * 0.18 + f32::from(row) * step_y;
        let col = if row == spec.variant % 4 {
            colors.accent
        } else {
            colors.hairline
        };
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x), px(y)),
                size: size(px(bar_w), px(bar_h)),
            },
            col,
        ));
    }
}

fn paint_radial_aperture(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let side = width.min(height);
    let cx = ox + width * 0.54;
    let cy = oy + height * 0.43;
    let outer_r = side * 0.34;
    let inner_r = side * 0.15;
    let stroke_w = (side * 0.015).clamp(0.9, 1.5);
    let spokes: u8 = if side >= 90.0 { 12 } else { 8 };

    stroke_circle(cx, cy, inner_r, stroke_w, colors.accent, window);

    let mut builder = PathBuilder::stroke(px(stroke_w));
    let phase = f32::from(spec.variant) * 0.12;
    for i in 0..spokes {
        let angle = phase + (f32::from(i) / f32::from(spokes)) * TAU;
        let (sin_a, cos_a) = angle.sin_cos();
        builder.move_to(point(px(cx + cos_a * inner_r), px(cy + sin_a * inner_r)));
        builder.line_to(point(px(cx + cos_a * outer_r), px(cy + sin_a * outer_r)));
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, colors.hairline);
    }
}

fn paint_technical_reticle(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let pad = width * 0.13;
    let arm = width * 0.15;
    let stroke_w = (width * 0.014).clamp(0.8, 1.4);
    let left = ox + pad;
    let right = ox + width - pad;
    let top = oy + pad;
    let bottom = oy + height - pad;

    let mut builder = PathBuilder::stroke(px(stroke_w));
    for (cx, cy, sx, sy) in [
        (left, top, 1.0_f32, 1.0_f32),
        (right, top, -1.0, 1.0),
        (right, bottom, -1.0, -1.0),
    ] {
        builder.move_to(point(px(cx + sx * arm), px(cy)));
        builder.line_to(point(px(cx), px(cy)));
        builder.line_to(point(px(cx), px(cy + sy * arm)));
    }
    let mid_x = ox + width * 0.56;
    let mid_y = oy + height * 0.42;
    let cross = width * 0.14;
    builder.move_to(point(px(mid_x - cross), px(mid_y)));
    builder.line_to(point(px(mid_x + cross), px(mid_y)));
    builder.move_to(point(px(mid_x), px(mid_y - cross)));
    builder.line_to(point(px(mid_x), px(mid_y + cross)));

    if let Ok(path) = builder.build() {
        window.paint_path(path, colors.hairline);
    }

    let badge = (width * 0.09).clamp(3.0, 10.0);
    let corner_x = if spec.variant.is_multiple_of(2) {
        right - badge * 1.4
    } else {
        left + badge * 0.4
    };
    window.paint_quad(fill(
        Bounds {
            origin: point(px(corner_x), px(top + badge * 0.4)),
            size: size(px(badge), px(badge)),
        },
        colors.accent,
    ));
}
