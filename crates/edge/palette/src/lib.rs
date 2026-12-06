//! Deterministic 3-stop smoked atmospheric palette extraction from album cover
//! artwork and per-album minimal architectural cover placeholders.

use image::imageops::FilterType;
use image::{ImageReader, Limits};
use std::io::Cursor;
use timbre_client_kernel::{Rgb, SmokedPalette};

const THUMB_SIDE: u32 = 24;
const HUE_BUCKETS: usize = 12;
const NEUTRAL_BUCKET: usize = HUE_BUCKETS;
const BUCKET_COUNT: usize = HUE_BUCKETS + 1;
/// Maximum cover art width or height in pixels accepted before rejecting decompression bombs.
pub const MAX_COVER_DIMENSION_PX: u32 = 4_096;
/// Maximum pixel decode allocation in bytes (`64 MiB`).
pub const MAX_COVER_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum sRGB relative luminance permitted for the obsidian-anchored base stop.
pub const MAX_BASE_LUMINANCE: f32 = 0.14;

/// Minimal deterministic geometric placeholder colors keyed uniquely to one album id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CoverPlaceholder {
    /// Deep matte sleeve background color.
    pub base: Rgb,
    /// Muted architectural secondary stripe/accent color.
    pub accent: Rgb,
    /// Subtle inner geometric hairline color.
    pub line: Rgb,
    /// Deterministic architectural motif variant (`0..4`).
    pub motif: u8,
}

#[derive(Clone, Copy, Default)]
struct BucketAccum {
    weight: f64,
    r_sum: f64,
    g_sum: f64,
    b_sum: f64,
}

impl BucketAccum {
    fn add(&mut self, rgb: Rgb, weight: f64) {
        self.weight += weight;
        self.r_sum += f64::from(rgb.r) * weight;
        self.g_sum += f64::from(rgb.g) * weight;
        self.b_sum += f64::from(rgb.b) * weight;
    }

    fn average_rgb(self) -> Rgb {
        if self.weight <= 0.0 {
            return SmokedPalette::MONO_DARK.stops[0];
        }
        Rgb::new(
            f64_to_u8(self.r_sum / self.weight),
            f64_to_u8(self.g_sum / self.weight),
            f64_to_u8(self.b_sum / self.weight),
        )
    }
}

/// Extract a deterministic 3-stop dark-smoked atmospheric palette from encoded
/// cover art bytes (`PNG`, `JPEG`, or `WebP`).
///
/// Returns `None` on empty, truncated, or unsupported payloads without panicking.
pub fn extract_smoked_palette(image_bytes: &[u8]) -> Option<SmokedPalette> {
    if image_bytes.is_empty() {
        return None;
    }
    let decoded = decode_bounded_image(image_bytes)?;
    let small = decoded
        .resize_exact(THUMB_SIDE, THUMB_SIDE, FilterType::Triangle)
        .to_rgb8();

    let mut buckets = [BucketAccum::default(); BUCKET_COUNT];
    for px in small.pixels() {
        let rgb = Rgb::new(px[0], px[1], px[2]);
        let (h, s, l) = rgb_to_hsl(rgb);
        // Downweight pure black borders and blown-out white frames slightly so
        // real artwork tones govern the smoked canvas.
        let luma_weight = 1.0 - (l - 0.5).abs() * 0.7;
        if s < 0.12 {
            buckets[NEUTRAL_BUCKET].add(rgb, f64::from(luma_weight.max(0.15)) * 0.55);
        } else {
            let sector = hue_to_sector(h);
            let chroma_weight = f64::from(luma_weight.max(0.2)) * (0.65 + f64::from(s) * 1.15);
            if let Some(bucket) = buckets.get_mut(sector) {
                bucket.add(rgb, chroma_weight);
            }
        }
    }

    let mut ranked: Vec<(usize, f64)> = buckets
        .iter()
        .enumerate()
        .filter(|(_, acc)| acc.weight > 0.0)
        .map(|(idx, acc)| (idx, acc.weight))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let first_idx = ranked.first().map_or(NEUTRAL_BUCKET, |&(idx, _)| idx);
    let primary_raw = buckets
        .get(first_idx)
        .copied()
        .map_or(SmokedPalette::MONO_DARK.stops[0], BucketAccum::average_rgb);
    let (h0, s0, _) = rgb_to_hsl(primary_raw);

    let secondary_raw = ranked
        .iter()
        .skip(1)
        .find(|&&(idx, _)| idx != NEUTRAL_BUCKET && hue_sector_distance(first_idx, idx) >= 2)
        .and_then(|&(idx, _)| buckets.get(idx).copied())
        .map(BucketAccum::average_rgb);

    let third_raw = ranked
        .iter()
        .skip(1)
        .find(|&&(idx, _)| {
            idx != NEUTRAL_BUCKET
                && hue_sector_distance(first_idx, idx) >= 1
                && secondary_raw.is_none_or(|sec| {
                    buckets
                        .get(idx)
                        .is_some_and(|bucket| color_distance_sq(sec, bucket.average_rgb()) > 600)
                })
        })
        .and_then(|&(idx, _)| buckets.get(idx).copied())
        .map(BucketAccum::average_rgb);

    let (h1, s1) = match secondary_raw {
        Some(rgb) => {
            let (h, s, _) = rgb_to_hsl(rgb);
            (h, s)
        }
        None => ((h0 + 38.0).rem_euclid(360.0), s0 * 0.78),
    };

    let (h2, s2) = match third_raw {
        Some(rgb) => {
            let (h, s, _) = rgb_to_hsl(rgb);
            (h, s)
        }
        None => ((h0 - 18.0).rem_euclid(360.0), (s0 * 0.92).min(0.40)),
    };

    let base = clamp_max_luminance(smoke_stop(h0, s0, 0.24, 0.42), MAX_BASE_LUMINANCE);
    let mid = clamp_max_luminance(smoke_stop(h1, s1, 0.17, 0.36), 0.10);
    let highlight = clamp_max_luminance(smoke_stop(h2, s2, 0.34, 0.44), 0.22);

    Some(SmokedPalette::new(base, mid, highlight))
}

/// Deterministic dark-smoked fallback palette keyed uniquely to `album_id`.
pub fn fallback_palette_for_album(album_id: &str) -> SmokedPalette {
    const HUE_ANCHORS: [f32; 6] = [14.0, 168.0, 198.0, 222.0, 266.0, 336.0];
    let hash = fnv1a_64(album_id.as_bytes());
    let anchor = HUE_ANCHORS
        .get(usize::try_from(hash % 6).unwrap_or(0))
        .copied()
        .unwrap_or(222.0);
    let jitter = i16::try_from((hash >> 8) % 17).unwrap_or(8) - 8;
    let hue = (anchor + f32::from(jitter)).rem_euclid(360.0);
    let sat_step = f32::from(u8::try_from((hash >> 16) % 100).unwrap_or(40)) / 100.0;
    let base_sat = 0.16 + sat_step * 0.14;
    let base = clamp_max_luminance(smoke_stop(hue, base_sat, 0.23, 0.32), MAX_BASE_LUMINANCE);
    let mid = clamp_max_luminance(
        smoke_stop((hue + 10.0).rem_euclid(360.0), base_sat * 0.85, 0.16, 0.28),
        0.09,
    );
    let highlight = clamp_max_luminance(
        smoke_stop((hue - 10.0).rem_euclid(360.0), base_sat * 1.1, 0.33, 0.36),
        0.19,
    );
    SmokedPalette::new(base, mid, highlight)
}

/// Deterministic minimal cover placeholder colors keyed uniquely to `album_id`.
///
/// Missing cover art renders this calm architectural placeholder rather than
/// recycling artwork from another album.
pub fn placeholder_for_album(album_id: &str) -> CoverPlaceholder {
    let hash = fnv1a_64(album_id.as_bytes());
    let hue = f32::from(u16::try_from(hash % 360).unwrap_or(0));
    let sat = 0.08 + (f32::from(u8::try_from((hash >> 12) % 100).unwrap_or(30)) / 100.0) * 0.10;
    let base = hsl_to_rgb(hue, sat, 0.12);
    let accent = hsl_to_rgb((hue + 24.0).rem_euclid(360.0), sat * 1.25, 0.20);
    let line = hsl_to_rgb(hue, sat * 0.7, 0.30);
    let motif = u8::try_from((hash >> 24) % 4).unwrap_or(0);
    CoverPlaceholder {
        base,
        accent,
        line,
        motif,
    }
}

/// Compute WCAG sRGB relative luminance in `0.0..=1.0`.
pub fn relative_luminance(rgb: Rgb) -> f32 {
    let r = srgb_to_linear(f32::from(rgb.r) / 255.0);
    let g = srgb_to_linear(f32::from(rgb.g) / 255.0);
    let b = srgb_to_linear(f32::from(rgb.b) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn decode_bounded_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_COVER_DIMENSION_PX);
    limits.max_image_height = Some(MAX_COVER_DIMENSION_PX);
    limits.max_alloc = Some(MAX_COVER_ALLOC_BYTES);

    let dim_reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let (width, height) = dim_reader.into_dimensions().ok()?;
    if width == 0
        || height == 0
        || width > MAX_COVER_DIMENSION_PX
        || height > MAX_COVER_DIMENSION_PX
    {
        return None;
    }

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn smoke_stop(hue: f32, raw_sat: f32, target_lightness: f32, max_sat: f32) -> Rgb {
    // Keep neutral/monochrome covers calm graphite; smoke saturated covers so
    // backgrounds remain deep, moody, and never neon.
    let sat = if raw_sat < 0.08 {
        raw_sat.min(0.06)
    } else {
        (0.14 + raw_sat * 0.34).min(max_sat)
    };
    hsl_to_rgb(hue, sat, target_lightness)
}

fn clamp_max_luminance(mut rgb: Rgb, max_luma: f32) -> Rgb {
    let mut guard = 0u8;
    while relative_luminance(rgb) > max_luma && guard < 16 {
        rgb = Rgb::new(
            f32_to_u8(f32::from(rgb.r) * 0.88),
            f32_to_u8(f32::from(rgb.g) * 0.88),
            f32_to_u8(f32::from(rgb.b) * 0.88),
        );
        guard += 1;
    }
    rgb
}

fn hue_to_sector(hue: f32) -> usize {
    let norm = hue.rem_euclid(360.0) / 30.0;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "norm is strictly bounded in 0.0..12.0 before truncating to hue bucket index"
    )]
    let idx = (norm.floor() as usize).min(HUE_BUCKETS - 1);
    idx
}

fn hue_sector_distance(a: usize, b: usize) -> usize {
    if a >= HUE_BUCKETS || b >= HUE_BUCKETS {
        return HUE_BUCKETS;
    }
    let diff = a.abs_diff(b);
    diff.min(HUE_BUCKETS - diff)
}

fn color_distance_sq(a: Rgb, b: Rgb) -> i32 {
    let dr = i32::from(a.r) - i32::from(b.r);
    let dg = i32::from(a.g) - i32::from(b.g);
    let db = i32::from(a.b) - i32::from(b.b);
    dr * dr + dg * dg + db * db
}

fn rgb_to_hsl(rgb: Rgb) -> (f32, f32, f32) {
    let red = f32::from(rgb.r) / 255.0;
    let green = f32::from(rgb.g) / 255.0;
    let blue = f32::from(rgb.b) / 255.0;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let light = f32::midpoint(max, min);
    let delta = max - min;
    if delta <= 1e-6 {
        return (220.0, 0.0, light);
    }
    let sat = delta / (1.0 - (2.0 * light - 1.0).abs()).max(1e-6);
    let hue = if (max - red).abs() <= 1e-6 {
        60.0 * (((green - blue) / delta).rem_euclid(6.0))
    } else if (max - green).abs() <= 1e-6 {
        60.0 * (((blue - red) / delta) + 2.0)
    } else {
        60.0 * (((red - green) / delta) + 4.0)
    };
    (
        hue.rem_euclid(360.0),
        sat.clamp(0.0, 1.0),
        light.clamp(0.0, 1.0),
    )
}

fn hsl_to_rgb(hue_deg: f32, saturation: f32, lightness: f32) -> Rgb {
    let hue = hue_deg.rem_euclid(360.0);
    let sat = saturation.clamp(0.0, 1.0);
    let light = lightness.clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let second = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let offset = light - chroma * 0.5;
    let (r1, g1, b1) = if hue < 60.0 {
        (chroma, second, 0.0)
    } else if hue < 120.0 {
        (second, chroma, 0.0)
    } else if hue < 180.0 {
        (0.0, chroma, second)
    } else if hue < 240.0 {
        (0.0, second, chroma)
    } else if hue < 300.0 {
        (second, 0.0, chroma)
    } else {
        (chroma, 0.0, second)
    };
    Rgb::new(
        f32_to_u8((r1 + offset) * 255.0),
        f32_to_u8((g1 + offset) * 255.0),
        f32_to_u8((b1 + offset) * 255.0),
    )
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channel value is clamped to 0.0..=255.0 before rounding to u8"
)]
fn f32_to_u8(v: f32) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channel value is clamped to 0.0..=255.0 before rounding to u8"
)]
fn f64_to_u8(v: f64) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}
