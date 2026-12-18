//! Artwork cover frames with rounded image quads, inset hairline edges, and
//! understated flat coverless placeholders with a centered disc glyph.

use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{
    BoxShadow, Div, Hsla, RenderImage, div, hsla, img, linear_color_stop, linear_gradient, point,
    prelude::*,
};
use std::sync::Arc;
use timbre_client_kernel::ThemeMode;

const MUTED_HUES: [f32; 8] = [0.60, 0.48, 0.78, 0.54, 0.06, 0.70, 0.38, 0.92];
const MUTED_SATS: [f32; 8] = [0.13, 0.12, 0.12, 0.14, 0.11, 0.15, 0.11, 0.12];
const DARK_SATS: [f32; 8] = [0.05, 0.04, 0.05, 0.05, 0.06, 0.06, 0.04, 0.05];
const DARK_LIGHTS: [f32; 8] = [0.16, 0.17, 0.16, 0.17, 0.18, 0.16, 0.17, 0.16];
const LIGHT_LIGHTS: [f32; 8] = [0.91, 0.90, 0.91, 0.90, 0.92, 0.91, 0.90, 0.91];
const LIGHT_SMALL_LIGHTS: [f32; 8] = [0.85, 0.84, 0.85, 0.84, 0.86, 0.85, 0.84, 0.85];

/// Deterministic coverless tile identity hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SleeveSpec {
    pub(crate) variant: u8,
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

        let variant = u8::try_from((hash >> 19) % 8).unwrap_or(0);
        Self { variant }
    }
}

/// Focal shadow preset for hero artwork (`Album Detail` or `Expand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoverShadow {
    None,
    Detail,
    Expand,
}

/// Render loaded cover artwork with rounded corners and an inset hairline edge,
/// or a flat muted coverless tile with a centered disc glyph when `art` is `None`.
#[expect(
    clippy::too_many_arguments,
    reason = "cover rendering combines optional decoded GPU image, deterministic identity, sizing, shadow, and theme"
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
    let shadow = if focal_shadow {
        CoverShadow::Detail
    } else {
        CoverShadow::None
    };
    render_cover_box_with_shadow(
        art, album_id, title, size_px, radius_px, shadow, theme, tokens,
    )
}

/// Render cover artwork with explicit [`CoverShadow`] depth preset.
#[expect(
    clippy::too_many_arguments,
    reason = "cover rendering combines optional decoded GPU image, deterministic identity, sizing, shadow preset, and theme"
)]
pub(crate) fn render_cover_box_with_shadow(
    art: Option<Arc<RenderImage>>,
    album_id: &str,
    title: &str,
    size_px: f32,
    radius_px: f32,
    shadow_kind: CoverShadow,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> Div {
    render_cover_box_with_shadow_scale(
        art,
        album_id,
        title,
        size_px,
        radius_px,
        shadow_kind,
        1.0,
        theme,
        tokens,
    )
}

/// Render cover artwork with explicit [`CoverShadow`] scaled by `shadow_scale` (`0..=1`).
#[expect(
    clippy::too_many_arguments,
    reason = "cover rendering combines optional decoded GPU image, deterministic identity, sizing, scaled shadow, and theme"
)]
pub(crate) fn render_cover_box_with_shadow_scale(
    art: Option<Arc<RenderImage>>,
    album_id: &str,
    title: &str,
    size_px: f32,
    radius_px: f32,
    shadow_kind: CoverShadow,
    shadow_scale: f32,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> Div {
    let mut frame = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .relative();

    let scale = shadow_scale.clamp(0.0, 1.0);
    if scale > 0.01
        && let Some(mut shadow) = cover_shadow(shadow_kind, theme)
    {
        shadow.color = shadow.color.opacity(scale);
        frame = frame.shadow(vec![shadow]);
    }

    let stroke_overlay = div()
        .absolute()
        .inset_0()
        .rounded(px(radius_px))
        .border_1()
        .border_color(tokens.image_outline);

    if let Some(render_img) = art {
        return frame
            .overflow_hidden()
            .child(
                img(render_img)
                    .w(px(size_px))
                    .h(px(size_px))
                    .rounded(px(radius_px))
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .child(stroke_overlay);
    }

    let spec = SleeveSpec::from_identity(album_id, title);
    let show_glyph = size_px >= 56.0;
    let (top_left, bottom_right, glyph_ink, tile_stroke) =
        placeholder_colors(spec.variant, show_glyph, theme, tokens);
    let glyph_px = (size_px * 0.24).clamp(10.0, 72.0);
    let tile_stroke_overlay = div()
        .absolute()
        .inset_0()
        .rounded(px(radius_px))
        .border_1()
        .border_color(tile_stroke);

    frame
        .overflow_hidden()
        .bg(linear_gradient(
            160.0,
            linear_color_stop(top_left, 0.0),
            linear_color_stop(bottom_right, 1.0),
        ))
        .flex()
        .items_center()
        .justify_center()
        .when(show_glyph, |slot| {
            slot.child(icon(Icon::Albums, glyph_px, glyph_ink))
        })
        .child(tile_stroke_overlay)
}

fn cover_shadow(kind: CoverShadow, theme: ThemeMode) -> Option<BoxShadow> {
    let is_light = theme == ThemeMode::Light;
    match kind {
        CoverShadow::None => None,
        CoverShadow::Detail => Some(BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if is_light { 0.16 } else { 0.45 }),
            offset: point(px(0.0), px(16.0)),
            blur_radius: px(40.0),
            spread_radius: px(0.0),
            inset: false,
        }),
        CoverShadow::Expand => Some(BoxShadow {
            color: hsla(0.0, 0.0, 0.0, if is_light { 0.18 } else { 0.50 }),
            offset: point(px(0.0), px(30.0)),
            blur_radius: px(80.0),
            spread_radius: px(0.0),
            inset: false,
        }),
    }
}

fn placeholder_colors(
    variant: u8,
    large_tile: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> (Hsla, Hsla, Hsla, Hsla) {
    let idx = usize::from(variant % 8);
    let hue = MUTED_HUES.get(idx).copied().unwrap_or(0.60);
    if theme == ThemeMode::Light {
        if large_tile {
            let sat = MUTED_SATS.get(idx).copied().unwrap_or(0.12);
            let base_l = LIGHT_LIGHTS.get(idx).copied().unwrap_or(0.91);
            let top_left = hsla(hue, sat, (base_l + 0.03).min(0.95), 1.0);
            let bottom_right = hsla(hue, sat, base_l, 1.0);
            let glyph = hsla(0.0, 0.0, 0.08, 0.24);
            (top_left, bottom_right, glyph, tokens.surface_line)
        } else {
            let base_l = LIGHT_SMALL_LIGHTS.get(idx).copied().unwrap_or(0.85);
            let top_left = hsla(hue, 0.08, (base_l + 0.02).min(0.88), 1.0);
            let bottom_right = hsla(hue, 0.08, base_l, 1.0);
            let glyph = hsla(0.0, 0.0, 0.08, 0.24);
            (top_left, bottom_right, glyph, hsla(0.0, 0.0, 0.0, 0.08))
        }
    } else {
        let sat = if theme == ThemeMode::Mono {
            0.0
        } else {
            DARK_SATS.get(idx).copied().unwrap_or(0.05)
        };
        let base_l = DARK_LIGHTS.get(idx).copied().unwrap_or(0.16);
        let top_left = hsla(hue, sat, (base_l + 0.02).min(0.20), 1.0);
        let bottom_right = hsla(hue, sat, base_l, 1.0);
        let glyph = hsla(0.0, 0.0, 1.0, 0.12);
        (top_left, bottom_right, glyph, hsla(0.0, 0.0, 1.0, 0.05))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn placeholder_seed_is_deterministic_and_covers_all_eight_hues() {
        let a1 = SleeveSpec::from_identity("alb-1", "AM");
        let a2 = SleeveSpec::from_identity("alb-1", "AM");
        assert_eq!(a1, a2);

        let mut seen = HashSet::new();
        for idx in 0..80_u32 {
            let spec = SleeveSpec::from_identity(&format!("alb-{idx}"), &format!("Album {idx}"));
            assert!(spec.variant < 8);
            let _ = seen.insert(spec.variant);
        }
        assert_eq!(seen.len(), 8);
    }
}
