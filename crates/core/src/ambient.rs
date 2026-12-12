//! Deterministic `160x100` 3-blob drifting atmospheric gradient renderer with
//! smooth C2 radial falloff, sub-LSB ordered dithering, and zero per-frame
//! allocations.

use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode, hsl_to_rgb, rgb_to_hsl};

/// Fixed horizontal resolution of the atmospheric field texture.
pub const AMBIENT_WIDTH: usize = 160;
/// Fixed vertical resolution of the atmospheric field texture.
pub const AMBIENT_HEIGHT: usize = 100;
/// Byte count of one `160x100` 4-channel frame.
pub const AMBIENT_BYTE_LEN: usize = AMBIENT_WIDTH * AMBIENT_HEIGHT * 4;

const CROSSFADE_RATE: f32 = 2.2;
const MAX_STEP_DT: f32 = 0.25;

#[derive(Clone, Copy)]
struct Blob {
    cx: f32,
    cy: f32,
    inv_radius: f32,
    rgb: [f32; 3],
    alpha: f32,
}

/// Reusable renderer for the glacial drifting atmospheric background field.
#[derive(Clone, Debug)]
pub struct AmbientField {
    current_stops: [[f32; 3]; 3],
    pixels: Vec<u8>,
}

impl Default for AmbientField {
    fn default() -> Self {
        Self::new()
    }
}

impl AmbientField {
    /// Allocate the reusable pixel buffer once.
    pub fn new() -> Self {
        Self {
            current_stops: palette_to_f32(SmokedPalette::OBSIDIAN),
            pixels: vec![0; AMBIENT_BYTE_LEN],
        }
    }

    /// Borrow the most recently rendered pixel buffer (`160 * 100 * 4` bytes).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Current blended 3-stop RGB values (for inspection and smooth-transition tests).
    pub fn current_stops(&self) -> [[f32; 3]; 3] {
        self.current_stops
    }

    /// Snap the current blended stops immediately to the target palette for
    /// `(theme, song_palette)` so explicit theme switches never smear across modes.
    pub fn snap_to(&mut self, theme: ThemeMode, song_palette: Option<SmokedPalette>) {
        self.current_stops = palette_to_f32(target_palette(theme, song_palette));
    }

    /// Advance color crossfade by `dt_secs` and render the field at `time_secs`
    /// in RGBA8 byte order.
    pub fn render_rgba(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
    ) -> &[u8] {
        self.render_inner(theme, song_palette, time_secs, dt_secs, false, 255)
    }

    /// Advance color crossfade by `dt_secs` and render the field at `time_secs`
    /// in BGRA8 byte order (matching `gpui::RenderImage`).
    pub fn render_bgra(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
    ) -> &[u8] {
        self.render_inner(theme, song_palette, time_secs, dt_secs, true, 255)
    }

    /// Advance color crossfade by `dt_secs` and render the field at `time_secs`
    /// in straight-alpha BGRA8 byte order with uniform `alpha` for native
    /// blurred-window compositing.
    pub fn render_bgra_with_alpha(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
        alpha: u8,
    ) -> &[u8] {
        self.render_inner(theme, song_palette, time_secs, dt_secs, true, alpha)
    }

    fn render_inner(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
        bgra: bool,
        alpha: u8,
    ) -> &[u8] {
        let is_light = theme == ThemeMode::Light;
        let target_f = palette_to_f32(target_palette(theme, song_palette));
        let safe_dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.min(MAX_STEP_DT)
        } else {
            0.0
        };
        let blend = 1.0 - (-safe_dt * CROSSFADE_RATE).exp();
        for (cur, tgt) in self.current_stops.iter_mut().zip(target_f.iter()) {
            for (c, t) in cur.iter_mut().zip(tgt.iter()) {
                *c += (*t - *c) * blend;
            }
        }

        let t = if time_secs.is_finite() {
            time_secs
        } else {
            0.0
        };
        let blobs = build_blobs(t, self.current_stops, theme);
        let base_stops = resolve_base_stops(theme, self.current_stops[0]);
        paint_field(&mut self.pixels, &blobs, base_stops, is_light, bgra, alpha);
        &self.pixels
    }
}

/// Resolve the target 3-stop ambient palette for `(theme, song_palette)`.
pub fn target_palette(theme: ThemeMode, song_palette: Option<SmokedPalette>) -> SmokedPalette {
    match theme {
        ThemeMode::Light => SmokedPalette::MONO_LIGHT,
        ThemeMode::Song => song_palette.map_or(SmokedPalette::MONO_DARK, SmokedPalette::velvet),
        ThemeMode::Mono => SmokedPalette::OBSIDIAN,
    }
}

fn build_blobs(t: f32, stops: [[f32; 3]; 3], theme: ThemeMode) -> [Blob; 3] {
    let w = f32::from(u16::try_from(AMBIENT_WIDTH).unwrap_or(160));
    let h = f32::from(u16::try_from(AMBIENT_HEIGHT).unwrap_or(100));
    let (a0, a1, a2) = match theme {
        ThemeMode::Light => (0.26, 0.22, 0.18),
        ThemeMode::Mono => (0.60, 0.22, 0.20),
        ThemeMode::Song => (0.18, 0.18, 0.12),
    };
    [
        Blob {
            cx: w * (0.28 + 0.14 * (t * 0.11).sin()),
            cy: h * (0.18 + 0.10 * (t * 0.09).cos()),
            inv_radius: 1.0 / (w * 0.72),
            rgb: stops[0],
            alpha: a0,
        },
        Blob {
            cx: w * (0.78 + 0.12 * (t * 0.08 + 1.2).cos()),
            cy: h * (0.76 + 0.12 * (t * 0.10 + 0.6).sin()),
            inv_radius: 1.0 / (w * 0.66),
            rgb: stops[1],
            alpha: a1,
        },
        Blob {
            cx: w * (0.52 + 0.15 * (t * 0.07 + 2.4).sin()),
            cy: h * (0.44 + 0.13 * (t * 0.08 + 1.8).cos()),
            inv_radius: 1.0 / (w * 0.56),
            rgb: stops[2],
            alpha: a2,
        },
    ]
}

fn paint_field(
    pixels: &mut [u8],
    blobs: &[Blob; 3],
    base_stops: [[f32; 3]; 3],
    is_light: bool,
    bgra: bool,
    out_alpha: u8,
) {
    let inv_diag =
        1.0 / f32::from(u16::try_from(AMBIENT_WIDTH + AMBIENT_HEIGHT - 2).unwrap_or(258));
    for (idx, chunk) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let col = idx % AMBIENT_WIDTH;
        let row = idx / AMBIENT_WIDTH;
        let px_x = f32::from(u16::try_from(col).unwrap_or(0));
        let px_y = f32::from(u16::try_from(row).unwrap_or(0));
        let diag = ((px_x + px_y) * inv_diag).clamp(0.0, 1.0);

        let mut rgb = sample_base_gradient(diag, base_stops);
        for blob in blobs {
            let dx = (px_x - blob.cx) * blob.inv_radius;
            let dy = (px_y - blob.cy) * blob.inv_radius;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq >= 1.0 {
                continue;
            }
            let u = 1.0 - dist_sq;
            // C2 smooth bell avoids pointed cone peaks and visible mid-ring ridges.
            let falloff = u * u * u;
            let alpha = (blob.alpha * falloff).clamp(0.0, 0.85);
            if is_light {
                for (dst, &src_ch) in rgb.iter_mut().zip(blob.rgb.iter()) {
                    let mult = (*dst * src_ch) / 255.0;
                    *dst = *dst * (1.0 - alpha) + mult * alpha;
                }
            } else {
                for (dst, &src_ch) in rgb.iter_mut().zip(blob.rgb.iter()) {
                    let src = src_ch * alpha;
                    *dst = 255.0 - ((255.0 - *dst) * (255.0 - src)) / 255.0;
                }
            }
        }

        // Sub-LSB 2x2 ordered dither breaks 8-bit quantization steps under hardware
        // bilinear upscaling without magnifying coarse noise into visible blotches.
        let dither = bayer2_dither(col, row);
        let red = f32_to_u8(rgb[0] + dither);
        let green = f32_to_u8(rgb[1] + dither);
        let blue = f32_to_u8(rgb[2] + dither);
        if bgra {
            *chunk = [blue, green, red, out_alpha];
        } else {
            *chunk = [red, green, blue, out_alpha];
        }
    }
}

fn resolve_base_stops(theme: ThemeMode, primary_stop: [f32; 3]) -> [[f32; 3]; 3] {
    if theme == ThemeMode::Light {
        return [
            [251.0, 252.0, 254.0],
            [247.0, 248.0, 251.0],
            [243.0, 245.0, 249.0],
        ];
    }
    let pure = [[10.0, 10.0, 10.0], [8.0, 8.0, 8.0], [12.0, 12.0, 12.0]];
    if theme != ThemeMode::Song {
        return [[30.0, 30.0, 46.0], [13.0, 13.0, 19.0], [5.0, 5.0, 8.0]];
    }
    let rgb = Rgb::new(
        f32_to_u8(primary_stop[0]),
        f32_to_u8(primary_stop[1]),
        f32_to_u8(primary_stop[2]),
    );
    let (hue, sat, _) = rgb_to_hsl(rgb);
    if sat < 0.08 {
        return pure;
    }
    let weight = ((sat - 0.08) / 0.20).clamp(0.0, 1.0);
    let tinted = [
        hsl_rgb_255(hue, 0.22, 0.060),
        hsl_rgb_255(hue, 0.22, 0.050),
        hsl_rgb_255(hue, 0.22, 0.070),
    ];
    [
        lerp_rgb(pure[0], tinted[0], weight),
        lerp_rgb(pure[1], tinted[1], weight),
        lerp_rgb(pure[2], tinted[2], weight),
    ]
}

fn hsl_rgb_255(hue: f32, sat: f32, light: f32) -> [f32; 3] {
    let (r, g, b) = hsl_to_rgb(hue, sat, light);
    [r * 255.0, g * 255.0, b * 255.0]
}

fn sample_base_gradient(t: f32, stops: [[f32; 3]; 3]) -> [f32; 3] {
    if t <= 0.5 {
        lerp_rgb(stops[0], stops[1], t * 2.0)
    } else {
        lerp_rgb(stops[1], stops[2], (t - 0.5) * 2.0)
    }
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

fn bayer2_dither(col: usize, row: usize) -> f32 {
    match (col & 1, row & 1) {
        (0, 0) => -0.375,
        (1, 0) => 0.125,
        (0, 1) => 0.375,
        _ => -0.125,
    }
}

fn palette_to_f32(palette: SmokedPalette) -> [[f32; 3]; 3] {
    [
        rgb_to_f32(palette.stops[0]),
        rgb_to_f32(palette.stops[1]),
        rgb_to_f32(palette.stops[2]),
    ]
}

fn rgb_to_f32(rgb: Rgb) -> [f32; 3] {
    [f32::from(rgb.r), f32::from(rgb.g), f32::from(rgb.b)]
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "value is clamped to 0.0..=255.0 before rounding to u8"
)]
fn f32_to_u8(value: f32) -> u8 {
    value.clamp(0.0, 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mean_luma(rgba: &[u8]) -> f32 {
        let mut sum = 0.0_f64;
        let pixels = rgba.as_chunks::<4>().0;
        for px in pixels {
            sum +=
                0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "test luminance summary across 16000 pixels"
        )]
        let avg = (sum / pixels.len() as f64) as f32;
        avg
    }

    #[test]
    fn renders_exact_rgba_dimensions_with_correct_polarity_and_song_convergence() {
        let mut field = AmbientField::new();
        let dark = field
            .render_rgba(ThemeMode::Mono, None, 2.0, 0.033)
            .to_vec();
        assert_eq!(dark.len(), AMBIENT_BYTE_LEN);
        let dark_px = dark.as_chunks::<4>().0;
        assert!(dark_px.iter().all(|px| px[3] == 255));
        let dark_luma = mean_luma(&dark);
        let min_r = dark_px.iter().map(|p| p[0]).min().unwrap();
        let max_r = dark_px.iter().map(|p| p[0]).max().unwrap();
        assert!(max_r > min_r + 10, "gradient must be non-uniform");
        let max_adj_delta = dark_px
            .windows(2)
            .enumerate()
            .filter(|(idx, _)| (idx + 1) % AMBIENT_WIDTH != 0)
            .map(|(_, pair)| pair[0][0].abs_diff(pair[1][0]))
            .max()
            .unwrap();
        assert!(
            max_adj_delta <= 2,
            "upscaled 160x100 gradient must stay silky smooth (got max delta {max_adj_delta})"
        );

        let mut light_field = AmbientField::new();
        for _ in 0..40 {
            light_field.render_rgba(ThemeMode::Light, None, 2.0, 0.05);
        }
        let light_luma = mean_luma(light_field.pixels());
        assert!(
            light_luma > dark_luma + 140.0,
            "Light ({light_luma}) must be much brighter than Mono ({dark_luma})"
        );

        let song_pal = SmokedPalette::new(
            Rgb::new(112, 48, 28),
            Rgb::new(32, 46, 82),
            Rgb::new(148, 82, 48),
        );
        let mut song_field = AmbientField::new();
        for step in 0..80 {
            let t = f32::from(u16::try_from(step).unwrap()) * 0.05;
            song_field.render_rgba(ThemeMode::Song, Some(song_pal), t, 0.05);
        }
        let stops = song_field.current_stops();
        let expected = song_pal.velvet();
        assert!((stops[0][0] - f32::from(expected.stops[0].r)).abs() < 2.0);
        assert!((stops[2][0] - f32::from(expected.stops[2].r)).abs() < 2.0);

        let mut translucent = AmbientField::new();
        let bgra_dark = translucent.render_bgra_with_alpha(ThemeMode::Mono, None, 1.5, 0.033, 202);
        assert_eq!(bgra_dark.len(), AMBIENT_BYTE_LEN);
        assert!(bgra_dark.as_chunks::<4>().0.iter().all(|px| px[3] == 202));
        let bgra_light =
            translucent.render_bgra_with_alpha(ThemeMode::Light, None, 1.5, 0.033, 238);
        assert!(bgra_light.as_chunks::<4>().0.iter().all(|px| px[3] == 238));
    }
}
