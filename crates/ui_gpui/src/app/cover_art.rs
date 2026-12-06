//! Smooth muted satin 2-stop gradient coverless sleeves and depth-framed
//! artwork cards built directly on GPUI `linear_gradient` and `RenderImage`.

use crate::theme::ThemeTokens;
use gpui::{
    BoxShadow, Div, FontWeight, Hsla, RenderImage, div, hsla, img, linear_color_stop,
    linear_gradient, point, prelude::*, px, rgba,
};
use std::sync::Arc;
use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};

const DARK_PAIRS: [(u32, u32); 6] = [
    (0x002c_354c, 0x001d_2232), // dusk-indigo
    (0x0025_3835, 0x001a_2524), // smoked-sage
    (0x003a_2b3d, 0x0024_1c28), // slate-plum
    (0x001f_3644, 0x0017_242e), // petrol-teal
    (0x003c_2f2a, 0x0026_1e1b), // warm-taupe
    (0x002f_2e46, 0x001f_1e30), // smoked-violet
];

const LIGHT_PAIRS: [(u32, u32); 6] = [
    (0x00dc_e2f0, 0x00ca_d3e6), // mist-indigo
    (0x00d8_e6e3, 0x00c5_d9d5), // mist-sage
    (0x00e8_dce8, 0x00d8_c8d9), // mist-plum
    (0x00d6_e5ee, 0x00c3_d7e3), // mist-teal
    (0x00ea_e1da, 0x00da_cdc3), // warm-stone
    (0x00e0_dff0, 0x00cf_cee5), // mist-violet
];

/// Deterministic satin sleeve parameters for one coverless album or track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SleeveSpec {
    pub(crate) variant: u8,
    pub(crate) bits: u64,
}

impl SleeveSpec {
    pub(crate) fn from_identity(album_id: &str, title: &str) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in album_id.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0x1f;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        for byte in title.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= hash >> 30;
        hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        hash ^= hash >> 27;
        hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
        hash ^= hash >> 31;

        let variant = u8::try_from((hash >> 19) % 6).unwrap_or(0);
        Self {
            variant,
            bits: hash,
        }
    }
}

#[derive(Clone, Copy)]
struct SatinStops {
    start: Hsla,
    end: Hsla,
    sheen_top: Hsla,
    sheen_fade: Hsla,
    top_rim: Hsla,
    ink: Hsla,
    tag_ink: Hsla,
}

fn hex_rgba(rgb: u32, alpha: u8) -> Hsla {
    rgba((rgb << 8) | u32::from(alpha)).into()
}

fn rgb_from_hex(hex: u32) -> Rgb {
    Rgb::new(
        u8::try_from((hex >> 16) & 0xff).unwrap_or(0),
        u8::try_from((hex >> 8) & 0xff).unwrap_or(0),
        u8::try_from(hex & 0xff).unwrap_or(0),
    )
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channel value is clamped to 0.0..=255.0 before rounding to u8"
)]
fn scale_rgb(rgb: Rgb, factor: f32) -> Rgb {
    Rgb::new(
        (f32::from(rgb.r) * factor).clamp(0.0, 255.0).round() as u8,
        (f32::from(rgb.g) * factor).clamp(0.0, 255.0).round() as u8,
        (f32::from(rgb.b) * factor).clamp(0.0, 255.0).round() as u8,
    )
}

/// Derive a cohesive dark-smoked ambient/accent palette matching the deterministic
/// coverless satin sleeve for `(album_id, title)`.
pub(crate) fn satin_sleeve_palette(album_id: &str, title: &str) -> SmokedPalette {
    let spec = SleeveSpec::from_identity(album_id, title);
    let idx = usize::from(spec.variant % 6);
    let (c0, c1) = DARK_PAIRS
        .get(idx)
        .copied()
        .unwrap_or((0x002c_354c, 0x001d_2232));
    let start = rgb_from_hex(c0);
    let end = rgb_from_hex(c1);
    let hi = scale_rgb(start, 1.48);
    SmokedPalette::new(start, end, hi)
}

fn satin_stops(variant: u8, theme: ThemeMode) -> SatinStops {
    let idx = usize::from(variant % 6);
    if theme == ThemeMode::Light {
        let (c0, c1) = LIGHT_PAIRS
            .get(idx)
            .copied()
            .unwrap_or((0x00dc_e2f0, 0x00ca_d3e6));
        SatinStops {
            start: hex_rgba(c0, 0xff),
            end: hex_rgba(c1, 0xff),
            sheen_top: hsla(0.0, 0.0, 1.0, 0.34),
            sheen_fade: hsla(0.0, 0.0, 1.0, 0.0),
            top_rim: hsla(0.0, 0.0, 1.0, 0.45),
            ink: hex_rgba(0x001c_202a, 0xc2),
            tag_ink: hex_rgba(0x001e_232e, 0x73),
        }
    } else {
        let (c0, c1) = DARK_PAIRS
            .get(idx)
            .copied()
            .unwrap_or((0x002c_354c, 0x001d_2232));
        SatinStops {
            start: hex_rgba(c0, 0xff),
            end: hex_rgba(c1, 0xff),
            sheen_top: hsla(0.0, 0.0, 1.0, 0.075),
            sheen_fade: hsla(0.0, 0.0, 1.0, 0.0),
            top_rim: hsla(0.0, 0.0, 1.0, 0.11),
            ink: hex_rgba(0x00ee_f1f7, 0xc4),
            tag_ink: hex_rgba(0x00ec_eff5, 0x73),
        }
    }
}

/// Extract a crisp 2-character uppercase monogram from an album or track title.
pub fn sleeve_monogram(title: &str) -> String {
    let mut words = title
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty());

    let mut out = String::new();
    match (words.next(), words.next()) {
        (Some(first), Some(second)) => {
            if let Some(ch) = first.chars().next() {
                push_upper(&mut out, ch);
            }
            if let Some(ch) = second.chars().next() {
                push_upper(&mut out, ch);
            }
        }
        (Some(single), None) => {
            for ch in single.chars().take(2) {
                push_upper(&mut out, ch);
            }
        }
        (None, _) => return "TM".to_owned(),
    }

    if out.is_empty() { "TM".to_owned() } else { out }
}

fn push_upper(out: &mut String, ch: char) {
    if let Some(up) = ch.to_uppercase().next() {
        out.push(up);
    }
}

/// Render loaded cover artwork, or a smooth muted satin sleeve when `art` is `None`.
#[expect(
    clippy::too_many_arguments,
    reason = "sleeve framing combines optional decoded GPU image, deterministic identity, sizing, and theme"
)]
pub(crate) fn render_cover_box(
    art: Option<Arc<RenderImage>>,
    album_id: &str,
    title: &str,
    size_px: f32,
    radius_px: f32,
    focal_shadow: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> Div {
    render_cover_box_tagged(
        art,
        album_id,
        title,
        None,
        size_px,
        radius_px,
        focal_shadow,
        theme,
        tokens,
    )
}

/// Render loaded cover artwork or a smooth satin sleeve with an optional
/// top-right technical format tag when `size_px >= 120.0`.
#[expect(
    clippy::too_many_arguments,
    reason = "sleeve framing combines optional decoded GPU image, identity, metadata tag, sizing, and theme"
)]
pub(crate) fn render_cover_box_tagged(
    art: Option<Arc<RenderImage>>,
    album_id: &str,
    title: &str,
    tag: Option<&str>,
    size_px: f32,
    radius_px: f32,
    focal_shadow: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> Div {
    let mut frame = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.line)
        .relative();

    if let Some(shadow) = sleeve_shadow(size_px, focal_shadow, theme) {
        frame = frame.shadow(vec![shadow]);
    }

    if let Some(render_img) = art {
        return frame.child(
            img(render_img)
                .w(px(size_px))
                .h(px(size_px))
                .object_fit(gpui::ObjectFit::Cover),
        );
    }

    decorate_satin_sleeve(frame, album_id, title, tag, size_px, theme)
}

fn sleeve_shadow(size_px: f32, focal_shadow: bool, theme: ThemeMode) -> Option<BoxShadow> {
    if focal_shadow {
        let alpha = if theme == ThemeMode::Light {
            0.14
        } else {
            0.36
        };
        Some(BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(px(0.0), px(14.0)),
            blur_radius: px(32.0),
            spread_radius: px(0.0),
        })
    } else if size_px >= 120.0 {
        let alpha = if theme == ThemeMode::Light {
            0.11
        } else {
            0.24
        };
        Some(BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(px(0.0), px(10.0)),
            blur_radius: px(22.0),
            spread_radius: px(0.0),
        })
    } else {
        None
    }
}

fn decorate_satin_sleeve(
    frame: Div,
    album_id: &str,
    title: &str,
    tag: Option<&str>,
    size_px: f32,
    theme: ThemeMode,
) -> Div {
    let spec = SleeveSpec::from_identity(album_id, title);
    let stops = satin_stops(spec.variant, theme);

    let sheen_overlay = div().absolute().inset_0().bg(linear_gradient(
        145.0,
        linear_color_stop(stops.sheen_top, 0.0),
        linear_color_stop(stops.sheen_fade, 0.65),
    ));
    let top_rim = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(1.0))
        .bg(stops.top_rim);

    let mut out = frame
        .bg(linear_gradient(
            135.0,
            linear_color_stop(stops.start, 0.0),
            linear_color_stop(stops.end, 1.0),
        ))
        .child(sheen_overlay)
        .child(top_rim);

    if size_px >= 120.0
        && let Some(tag_text) = tag.filter(|t| !t.trim().is_empty())
    {
        let pad_px = (size_px * 0.085).round().clamp(10.0, 18.0);
        let tag_font = (size_px * 0.056).round().clamp(10.0, 13.0);
        out = out.child(
            div()
                .absolute()
                .top(px(pad_px))
                .right(px(pad_px))
                .text_size(px(tag_font))
                .font_weight(FontWeight::MEDIUM)
                .text_color(stops.tag_ink)
                .child(tag_text.to_owned()),
        );
    }

    if size_px >= 48.0 {
        let monogram = sleeve_monogram(title);
        let font_px = (size_px * 0.20).round().clamp(14.0, 62.0);
        let pad_px = (size_px * 0.08).round().clamp(8.0, 18.0);
        out = out.child(
            div()
                .absolute()
                .bottom(px(pad_px * 0.85))
                .left(px(pad_px))
                .text_size(px(font_px))
                .line_height(px(font_px + 2.0))
                .font_weight(FontWeight::BOLD)
                .text_color(stops.ink)
                .child(monogram),
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn monogram_and_satin_sleeve_seed_are_deterministic_and_varied() {
        assert_eq!(sleeve_monogram("AM"), "AM");
        assert_eq!(sleeve_monogram("ASTROWORLD"), "AS");
        assert_eq!(sleeve_monogram("Best Of"), "BO");
        assert_eq!(sleeve_monogram("good kid mAAd city"), "GK");
        assert_eq!(sleeve_monogram("In Rainbows"), "IR");
        assert_eq!(sleeve_monogram(""), "TM");

        let a1 = SleeveSpec::from_identity("alb-1", "AM");
        let a2 = SleeveSpec::from_identity("alb-1", "AM");
        assert_eq!(a1, a2);

        let mut seen = HashSet::new();
        for idx in 0..40_u32 {
            let spec = SleeveSpec::from_identity(&format!("alb-{idx}"), &format!("Album {idx}"));
            assert!(spec.variant < 6);
            let _ = seen.insert(spec.variant);
        }
        assert_eq!(seen.len(), 6);
    }
}
