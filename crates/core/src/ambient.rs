//! Deterministic `160x100` 3-blob drifting atmospheric gradient renderer with
//! precomputed monochrome film grain and zero per-frame allocations.

use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};

/// Fixed horizontal resolution of the atmospheric field texture.
pub const AMBIENT_WIDTH: usize = 160;
/// Fixed vertical resolution of the atmospheric field texture.
pub const AMBIENT_HEIGHT: usize = 100;
/// Byte count of one `160x100` 4-channel frame.
pub const AMBIENT_BYTE_LEN: usize = AMBIENT_WIDTH * AMBIENT_HEIGHT * 4;

const CROSSFADE_RATE: f32 = 2.2;
const MAX_STEP_DT: f32 = 0.25;
const GRAIN_AMPLITUDE: f32 = 3.2;

#[derive(Clone, Copy)]
struct Blob {
    cx: f32,
    cy: f32,
    inv_radius: f32,
    rgb: [f32; 3],
    alpha: f32,
}

/// Reusable renderer for Round 5's glacial drifting background field.
#[derive(Clone, Debug)]
pub struct AmbientField {
    current_stops: [[f32; 3]; 3],
    grain: Vec<i8>,
    pixels: Vec<u8>,
}

impl Default for AmbientField {
    fn default() -> Self {
        Self::new()
    }
}

impl AmbientField {
    /// Allocate the reusable pixel buffer and precompute the deterministic
    /// monochrome film-grain mask once.
    pub fn new() -> Self {
        Self {
            current_stops: palette_to_f32(SmokedPalette::MONO_DARK),
            grain: build_grain_table(AMBIENT_WIDTH * AMBIENT_HEIGHT),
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

    /// Advance color crossfade by `dt_secs` and render the field at `time_secs`
    /// in RGBA8 byte order.
    pub fn render_rgba(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
    ) -> &[u8] {
        self.render_inner(theme, song_palette, time_secs, dt_secs, false)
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
        self.render_inner(theme, song_palette, time_secs, dt_secs, true)
    }

    fn render_inner(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        time_secs: f32,
        dt_secs: f32,
        bgra: bool,
    ) -> &[u8] {
        let is_light = theme == ThemeMode::Light;
        let target = match theme {
            ThemeMode::Light => SmokedPalette::MONO_LIGHT,
            ThemeMode::Song => song_palette.unwrap_or(SmokedPalette::MONO_DARK),
            ThemeMode::Mono => SmokedPalette::MONO_DARK,
        };
        let target_f = palette_to_f32(target);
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
        let blobs = build_blobs(t, self.current_stops, is_light);
        paint_field(&mut self.pixels, &self.grain, &blobs, is_light, bgra);
        &self.pixels
    }
}

fn build_blobs(t: f32, stops: [[f32; 3]; 3], is_light: bool) -> [Blob; 3] {
    let w = f32::from(u16::try_from(AMBIENT_WIDTH).unwrap_or(160));
    let h = f32::from(u16::try_from(AMBIENT_HEIGHT).unwrap_or(100));
    [
        Blob {
            cx: w * (0.34 + 0.14 * (t * 0.11).sin()),
            cy: h * (0.20 + 0.11 * (t * 0.09).cos()),
            inv_radius: 1.0 / (w * 0.66),
            rgb: stops[0],
            alpha: 0.56,
        },
        Blob {
            cx: w * (0.74 + 0.13 * (t * 0.08 + 1.2).cos()),
            cy: h * (0.72 + 0.13 * (t * 0.10 + 0.6).sin()),
            inv_radius: 1.0 / (w * 0.60),
            rgb: stops[1],
            alpha: 0.48,
        },
        Blob {
            cx: w * (0.50 + 0.16 * (t * 0.07 + 2.4).sin()),
            cy: h * (0.45 + 0.14 * (t * 0.08 + 1.8).cos()),
            inv_radius: 1.0 / (w * 0.48),
            rgb: stops[2],
            alpha: if is_light { 0.42 } else { 0.36 },
        },
    ]
}

fn paint_field(pixels: &mut [u8], grain: &[i8], blobs: &[Blob; 3], is_light: bool, bgra: bool) {
    let inv_diag =
        1.0 / f32::from(u16::try_from(AMBIENT_WIDTH + AMBIENT_HEIGHT - 2).unwrap_or(258));
    for (idx, chunk) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let px_x = f32::from(u16::try_from(idx % AMBIENT_WIDTH).unwrap_or(0));
        let px_y = f32::from(u16::try_from(idx / AMBIENT_WIDTH).unwrap_or(0));
        let diag = ((px_x + px_y) * inv_diag).clamp(0.0, 1.0);

        let mut rgb = base_gradient(diag, is_light);
        for blob in blobs {
            let dx = px_x - blob.cx;
            let dy = px_y - blob.cy;
            let dist = (dx * dx + dy * dy).sqrt() * blob.inv_radius;
            if dist >= 1.0 {
                continue;
            }
            let falloff = radial_falloff(dist);
            let alpha = (blob.alpha * falloff).clamp(0.0, 0.88);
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

        let dither = f32::from(grain.get(idx).copied().unwrap_or(0)) * (GRAIN_AMPLITUDE / 127.0);
        let red = f32_to_u8(rgb[0] + dither);
        let green = f32_to_u8(rgb[1] + dither);
        let blue = f32_to_u8(rgb[2] + dither);
        if bgra {
            *chunk = [blue, green, red, 255];
        } else {
            *chunk = [red, green, blue, 255];
        }
    }
}

fn base_gradient(t: f32, is_light: bool) -> [f32; 3] {
    let (c0, c1, c2) = if is_light {
        (
            [244.0, 245.0, 248.0],
            [236.0, 238.0, 243.0],
            [228.0, 231.0, 239.0],
        )
    } else {
        ([16.0, 17.0, 21.0], [9.0, 10.0, 13.0], [18.0, 20.0, 26.0])
    };
    if t <= 0.5 {
        lerp_rgb(c0, c1, t * 2.0)
    } else {
        lerp_rgb(c1, c2, (t - 0.5) * 2.0)
    }
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

/// Two-segment radial falloff matching Round 5 stops `(0.0 -> 1.0, 0.55 -> 0.38, 1.0 -> 0.0)`.
fn radial_falloff(dist: f32) -> f32 {
    if dist <= 0.55 {
        let u = dist / 0.55;
        1.0 - 0.62 * u
    } else {
        let u = (dist - 0.55) / 0.45;
        0.38 * (1.0 - u)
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

fn build_grain_table(len: usize) -> Vec<i8> {
    let mut state: u32 = 0x5f37_59df;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let signed = i8::from_le_bytes([state.to_le_bytes()[0]]);
        out.push(signed);
    }
    out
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
        assert!((stops[0][0] - 112.0).abs() < 2.0);
        assert!((stops[2][0] - 148.0).abs() < 2.0);
    }
}
