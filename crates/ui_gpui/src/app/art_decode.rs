//! Decompression-bomb-safe cover art image decoding into BGRA8 GPUI textures.

use gpui::RenderImage;
use image::imageops::FilterType;
use image::{Frame, ImageReader, Limits, RgbaImage};
use std::io::Cursor;
use std::sync::Arc;
use timbre_edge_palette::{MAX_COVER_ALLOC_BYTES, MAX_COVER_DIMENSION_PX};

/// Decode encoded cover bytes (`PNG`/`JPEG`/`WebP`) into a BGRA8 `gpui::RenderImage`
/// scaled to fit inside `max_dim x max_dim`, rejecting decompression bombs above
/// `4096x4096` or `64 MiB` decoded allocation before allocating pixel buffers.
pub fn decode_to_render_image(bytes: &[u8], max_dim: u32) -> Option<Arc<RenderImage>> {
    let decoded = decode_validated_image(bytes)?;
    let side = max_dim.max(16);
    let resized = if decoded.width() > side || decoded.height() > side {
        decoded.resize(side, side, FilterType::Triangle)
    } else {
        decoded
    };
    encode_bgra_render_image(&resized)
}

/// Decode cover bytes into a square `1:1` `gpui::RenderImage` (center-cropped
/// before resizing to `max_dim`) so GPUI `ObjectFit::Cover` never shifts
/// rounded image corners outside square cover containers.
pub fn decode_square_cover_image(bytes: &[u8], max_dim: u32) -> Option<Arc<RenderImage>> {
    let decoded = decode_validated_image(bytes)?;
    let w = decoded.width();
    let h = decoded.height();
    let square = if w == h {
        decoded
    } else {
        let crop_side = w.min(h);
        let x = (w - crop_side) / 2;
        let y = (h - crop_side) / 2;
        decoded.crop_imm(x, y, crop_side, crop_side)
    };
    let side = max_dim.max(16);
    let resized = if square.width() > side {
        square.resize_exact(side, side, FilterType::Triangle)
    } else {
        square
    };
    encode_bgra_render_image(&resized)
}

fn decode_validated_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    if bytes.is_empty() {
        return None;
    }
    let dim_reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let (w, h) = dim_reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MAX_COVER_DIMENSION_PX || h > MAX_COVER_DIMENSION_PX {
        return None;
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_COVER_DIMENSION_PX);
    limits.max_image_height = Some(MAX_COVER_DIMENSION_PX);
    limits.max_alloc = Some(MAX_COVER_ALLOC_BYTES);

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

fn encode_bgra_render_image(image: &image::DynamicImage) -> Option<Arc<RenderImage>> {
    let mut rgba = image.to_rgba8();
    // GPUI expects BGRA8 pixel order inside `RenderImage` frames.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let width = rgba.width();
    let height = rgba.height();
    let bgra_img = RgbaImage::from_raw(width, height, rgba.into_raw())?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(bgra_img)])))
}
