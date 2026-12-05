//! Ten deterministic Swiss / Dieter Rams architectural sleeve motifs (parts 1..=5
//! here, parts 6..=10 in `cover_motifs_b.rs`).

use crate::app::cover_art::{SleeveColors, SleeveSpec};
use crate::app::cover_motifs_b::paint_sleeve_motif_extra;
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Window, fill, point, px, size};

pub(crate) fn paint_sleeve_artwork(
    bounds: Bounds<Pixels>,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let width = f32::from(bounds.size.width).max(1.0);
    let height = f32::from(bounds.size.height).max(1.0);
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);

    match spec.motif {
        0 => paint_concentric_grooves(ox, oy, width, height, spec, colors, window),
        1 => paint_swiss_grid(ox, oy, width, height, spec, colors, window),
        2 => paint_harmonic_bars(ox, oy, width, height, spec, colors, window),
        3 => paint_dot_constellation(ox, oy, width, height, spec, colors, window),
        4 => paint_diagonal_grille(ox, oy, width, height, spec, colors, window),
        _ => paint_sleeve_motif_extra(ox, oy, width, height, spec, colors, window),
    }
}

fn paint_concentric_grooves(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let shift_x = if spec.variant.is_multiple_of(2) {
        0.58
    } else {
        0.52
    };
    let cx = ox + width * shift_x;
    let cy = oy + height * 0.44;
    let max_r = width.min(height) * 0.36;
    let stroke_w = (width * 0.015).clamp(0.9, 1.6);

    for (idx, frac) in [1.0_f32, 0.74, 0.50, 0.28].iter().enumerate() {
        let radius = max_r * frac;
        if radius < 2.0 {
            continue;
        }
        let color = if idx == 1 {
            colors.accent
        } else {
            colors.hairline
        };
        stroke_circle(cx, cy, radius, stroke_w, color, window);
    }

    let spindle = (width * 0.06).clamp(2.0, 6.0);
    window.paint_quad(fill(
        Bounds {
            origin: point(px(cx - spindle * 0.5), px(cy - spindle * 0.5)),
            size: size(px(spindle), px(spindle)),
        },
        colors.ink.opacity(0.65),
    ));
}

fn paint_swiss_grid(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let pad = width * 0.11;
    let inner_w = width - pad * 2.0;
    let inner_h = height - pad * 2.0;
    let cell_w = inner_w / 3.0;
    let cell_h = inner_h / 3.0;

    let col = f32::from((spec.variant % 2) + 1);
    let row = f32::from((spec.variant / 2) % 2);
    window.paint_quad(fill(
        Bounds {
            origin: point(px(ox + pad + col * cell_w), px(oy + pad + row * cell_h)),
            size: size(px(cell_w), px(cell_h)),
        },
        colors.accent,
    ));

    let line_t = (width * 0.012).clamp(0.8, 1.2);
    for grid_idx in 0_u8..=3 {
        let step = f32::from(grid_idx);
        let line_x = ox + pad + step * cell_w;
        let line_y = oy + pad + step * cell_h;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(line_x), px(oy + pad)),
                size: size(px(line_t), px(inner_h)),
            },
            colors.hairline,
        ));
        window.paint_quad(fill(
            Bounds {
                origin: point(px(ox + pad), px(line_y)),
                size: size(px(inner_w), px(line_t)),
            },
            colors.hairline,
        ));
    }
}

fn paint_harmonic_bars(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let count: usize = if width >= 90.0 { 9 } else { 5 };
    let pad_x = width * 0.16;
    let span_w = width - pad_x * 2.0;
    let step = span_w / f32::from(u16::try_from(count).unwrap_or(5));
    let bar_w = (step * 0.52).max(1.8);
    let center_y = oy + height * 0.40;
    let max_half = height * 0.24;

    window.paint_quad(fill(
        Bounds {
            origin: point(px(ox + pad_x * 0.7), px(center_y)),
            size: size(px(width - pad_x * 1.4), px(1.0)),
        },
        colors.hairline,
    ));

    for idx in 0..count {
        let shift = (idx * 5) % 48;
        let raw = u8::try_from((spec.bits >> shift) & 0x0f).unwrap_or(7);
        let amp = 0.22 + (f32::from(raw) / 15.0) * 0.78;
        let half_h = (max_half * amp).max(2.0);
        let bar_x =
            ox + pad_x + f32::from(u16::try_from(idx).unwrap_or(0)) * step + (step - bar_w) * 0.5;
        let color = if idx == usize::from(spec.variant) % count {
            colors.ink.opacity(0.75)
        } else {
            colors.accent
        };
        window.paint_quad(fill(
            Bounds {
                origin: point(px(bar_x), px(center_y - half_h)),
                size: size(px(bar_w), px(half_h * 2.0)),
            },
            color,
        ));
    }
}

fn paint_dot_constellation(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let grid: u8 = if width >= 90.0 { 6 } else { 4 };
    let pad = width * 0.18;
    let span = (width.min(height) - pad * 2.0) / f32::from(grid.saturating_sub(1).max(1));
    let phase = f32::from(spec.variant) * 0.45;

    for row in 0..grid {
        for col in 0..grid {
            let wave = f32::midpoint(
                (f32::from(row) * 0.85 + f32::from(col) * 0.65 + phase).sin(),
                1.0,
            );
            if wave < 0.24 {
                continue;
            }
            let dot = (width * (0.025 + wave * 0.045)).clamp(1.6, 8.0);
            let cx = ox + pad + f32::from(col) * span;
            let cy = oy + pad * 0.65 + f32::from(row) * span * 0.86;
            let color = if wave > 0.78 {
                colors.ink.opacity(0.62)
            } else {
                colors.hairline.opacity((0.35 + wave * 0.65).min(1.0))
            };
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(cx - dot * 0.5), px(cy - dot * 0.5)),
                    size: size(px(dot), px(dot)),
                },
                color,
            ));
        }
    }
}

fn paint_diagonal_grille(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    spec: SleeveSpec,
    colors: SleeveColors,
    window: &mut Window,
) {
    let inset = width * 0.12;
    let left = ox + inset;
    let right = ox + width - inset;
    let top = oy + inset;
    let bottom = oy + height - inset;
    let lines: u8 = if width >= 90.0 { 8 } else { 5 };
    let step = (width + height - inset * 4.0) / f32::from(lines + 1);
    let stroke_w = (width * 0.015).clamp(0.9, 1.5);

    let mut builder = PathBuilder::stroke(px(stroke_w));
    for idx in 1..=lines {
        let diag = step * f32::from(idx);
        let start_x = (left + diag).min(right);
        let start_y = top + (left + diag - start_x);
        let end_y = (top + diag).min(bottom);
        let end_x = left + (top + diag - end_y);
        if start_y < bottom && end_x < right {
            builder.move_to(point(px(start_x), px(start_y)));
            builder.line_to(point(px(end_x), px(end_y)));
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, colors.hairline);
    }

    let rule_y = oy + height * (0.26 + f32::from(spec.variant % 3) * 0.14);
    window.paint_quad(fill(
        Bounds {
            origin: point(px(left), px(rule_y)),
            size: size(px(right - left), px((width * 0.03).clamp(1.5, 4.0))),
        },
        colors.accent,
    ));
}

pub(crate) fn stroke_circle(
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_w: f32,
    color: Hsla,
    window: &mut Window,
) {
    let mut builder = PathBuilder::stroke(px(stroke_w));
    builder.move_to(point(px(cx + radius), px(cy)));
    builder.arc_to(
        point(px(radius), px(radius)),
        px(0.0),
        false,
        true,
        point(px(cx - radius), px(cy)),
    );
    builder.arc_to(
        point(px(radius), px(radius)),
        px(0.0),
        false,
        true,
        point(px(cx + radius), px(cy)),
    );
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}
