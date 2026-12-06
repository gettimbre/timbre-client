//! Integration tests for deterministic smoked palette extraction and album fallbacks.

use image::{ImageFormat, RgbImage};
use std::io::Cursor;
use timbre_edge_palette::{
    MAX_BASE_LUMINANCE, extract_smoked_palette, fallback_palette_for_album, placeholder_for_album,
    relative_luminance,
};

fn encode_test_image(
    format: ImageFormat,
    top: [u8; 3],
    bottom: [u8; 3],
) -> Result<Vec<u8>, image::ImageError> {
    let mut img = RgbImage::new(32, 32);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let color = if y < 16 {
            top
        } else if x < 16 {
            bottom
        } else {
            [
                top[0].saturating_add(bottom[0]) / 2,
                top[1].saturating_add(bottom[1]) / 2,
                top[2].saturating_add(bottom[2]) / 2,
            ]
        };
        *px = image::Rgb(color);
    }
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), format)?;
    Ok(buf)
}

#[test]
fn extracts_deterministic_smoked_palette_from_png_and_jpeg_within_luminance_bounds() {
    let png = encode_test_image(ImageFormat::Png, [255, 40, 20], [20, 120, 255])
        .expect("encode test PNG");
    let pal_a = extract_smoked_palette(&png).expect("valid PNG must yield palette");
    let pal_b = extract_smoked_palette(&png).expect("repeated extraction must succeed");
    assert_eq!(pal_a, pal_b, "extraction must be strictly deterministic");

    let base_luma = relative_luminance(pal_a.stops[0]);
    assert!(
        base_luma <= MAX_BASE_LUMINANCE,
        "base luminance {base_luma} exceeded obsidian cap {MAX_BASE_LUMINANCE}"
    );
    assert_ne!(pal_a.stops[0], pal_a.stops[1]);
    assert_ne!(pal_a.stops[0], pal_a.stops[2]);

    let jpeg = encode_test_image(ImageFormat::Jpeg, [245, 210, 60], [30, 190, 160])
        .expect("encode test JPEG");
    let pal_jpg = extract_smoked_palette(&jpeg).expect("valid JPEG must yield palette");
    assert!(relative_luminance(pal_jpg.stops[0]) <= MAX_BASE_LUMINANCE);
    assert_ne!(
        pal_a, pal_jpg,
        "distinct covers must yield distinct palettes"
    );
}

#[test]
fn rejects_empty_and_corrupt_bytes_and_generates_deterministic_album_fallbacks() {
    assert!(extract_smoked_palette(&[]).is_none());
    assert!(extract_smoked_palette(b"not an image payload at all").is_none());

    let fb1 = fallback_palette_for_album("album-a");
    let fb1_again = fallback_palette_for_album("album-a");
    let fb2 = fallback_palette_for_album("album-b");
    assert_eq!(fb1, fb1_again);
    assert_ne!(fb1, fb2);
    assert!(relative_luminance(fb1.stops[0]) <= MAX_BASE_LUMINANCE);

    let ph1 = placeholder_for_album("album-a");
    let ph2 = placeholder_for_album("album-b");
    assert_eq!(ph1, placeholder_for_album("album-a"));
    assert_ne!(ph1, ph2);
}

fn png_with_ihdr_dimensions(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(17);
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    let crc = crc32_ieee(&ihdr);
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn rejects_oversized_png_decompression_bomb_headers_without_allocating() {
    let bomb_square = png_with_ihdr_dimensions(10_000, 10_000);
    assert!(extract_smoked_palette(&bomb_square).is_none());

    let bomb_strip = png_with_ihdr_dimensions(16_777_216, 1);
    assert!(extract_smoked_palette(&bomb_strip).is_none());
}

fn hue_degrees(rgb: timbre_client_kernel::Rgb) -> f32 {
    let r = f32::from(rgb.r) / 255.0;
    let g = f32::from(rgb.g) / 255.0;
    let b = f32::from(rgb.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta <= 1e-6 {
        return 220.0;
    }
    let hue = if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    hue.rem_euclid(360.0)
}

#[test]
fn fallback_palettes_avoid_muddy_olive_band() {
    for idx in 0..120_u32 {
        let pal = fallback_palette_for_album(&format!("album-{idx}"));
        for stop in pal.stops {
            let h = hue_degrees(stop);
            assert!(
                !(45.0..=135.0).contains(&h),
                "album-{idx} produced muddy hue {h:.1} deg in {stop:?}"
            );
        }
    }
}
