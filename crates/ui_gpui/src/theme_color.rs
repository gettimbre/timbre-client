//! HSL/sRGB color math, WCAG relative luminance contrast, Aura accent
//! derivation, and gradient wash helpers for `crate::theme`.

use gpui::{Hsla, Rgba, hsla};
use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};

#[derive(Clone, Copy)]
pub(crate) struct AccentSpec {
    pub(crate) accent: Hsla,
    pub(crate) soft_fill: Hsla,
    pub(crate) on_accent: Hsla,
    pub(crate) sphere_hot: Hsla,
}

pub(crate) fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
    .into()
}

fn rgb_to_hsl(rgb: Rgb) -> (f32, f32, f32) {
    let r = f32::from(rgb.r) / 255.0;
    let g = f32::from(rgb.g) / 255.0;
    let b = f32::from(rgb.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let light = f32::midpoint(max, min);
    let delta = max - min;
    if delta <= 1e-6 {
        return (0.0, 0.0, light);
    }
    let sat = delta / (1.0 - (2.0 * light - 1.0).abs()).max(1e-6);
    let hue_deg = if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (
        (hue_deg / 360.0).rem_euclid(1.0),
        sat.clamp(0.0, 1.0),
        light.clamp(0.0, 1.0),
    )
}

fn hsl_to_rgb(hue_norm: f32, sat: f32, light: f32) -> (f32, f32, f32) {
    let hue = (hue_norm * 360.0).rem_euclid(360.0);
    let sat_clamped = sat.clamp(0.0, 1.0);
    let light_clamped = light.clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * light_clamped - 1.0).abs()) * sat_clamped;
    let mid_component = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let offset = light_clamped - chroma * 0.5;
    let (r1, g1, b1) = if hue < 60.0 {
        (chroma, mid_component, 0.0)
    } else if hue < 120.0 {
        (mid_component, chroma, 0.0)
    } else if hue < 180.0 {
        (0.0, chroma, mid_component)
    } else if hue < 240.0 {
        (0.0, mid_component, chroma)
    } else if hue < 300.0 {
        (mid_component, 0.0, chroma)
    } else {
        (chroma, 0.0, mid_component)
    };
    (
        (r1 + offset).clamp(0.0, 1.0),
        (g1 + offset).clamp(0.0, 1.0),
        (b1 + offset).clamp(0.0, 1.0),
    )
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance_rgb(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

fn relative_luminance_hsl(hue: f32, sat: f32, light: f32) -> f32 {
    let (r, g, b) = hsl_to_rgb(hue, sat, light);
    relative_luminance_rgb(r, g, b)
}

fn steer_hue(raw_hue: f32) -> f32 {
    if (0.13..=0.32).contains(&raw_hue) {
        if raw_hue < 0.21 { 0.08 } else { 0.42 }
    } else {
        raw_hue
    }
}

fn pure_accent(is_light: bool) -> AccentSpec {
    if is_light {
        let ink = rgba_u8(21, 23, 28, 1.0);
        AccentSpec {
            accent: ink,
            soft_fill: hsla(0.0, 0.0, 0.0, 0.06),
            on_accent: rgba_u8(255, 255, 255, 1.0),
            sphere_hot: ink,
        }
    } else {
        let ink = rgba_u8(242, 244, 248, 1.0);
        AccentSpec {
            accent: ink,
            soft_fill: hsla(0.0, 0.0, 1.0, 0.08),
            on_accent: rgba_u8(14, 16, 21, 1.0),
            sphere_hot: ink,
        }
    }
}

pub(crate) fn derive_accent(
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    is_light: bool,
) -> AccentSpec {
    if theme == ThemeMode::Mono {
        return pure_accent(is_light);
    }
    let Some(pal) = song_palette else {
        return pure_accent(is_light);
    };
    let (h_hi, s_hi, _) = rgb_to_hsl(pal.stops[2]);
    let (h_pri, s_pri, _) = rgb_to_hsl(pal.stops[0]);
    let (raw_hue, raw_sat) = if s_hi >= 0.08 {
        (h_hi, s_hi)
    } else if s_pri >= 0.08 {
        (h_pri, s_pri)
    } else {
        return pure_accent(is_light);
    };

    let hue = steer_hue(raw_hue);
    let sat = raw_sat.clamp(0.40, 0.60);
    let light = if is_light { 0.42 } else { 0.64 };
    let accent_lum = relative_luminance_hsl(hue, sat, light);
    let dark_lum = relative_luminance_rgb(14.0 / 255.0, 16.0 / 255.0, 21.0 / 255.0);
    let contrast_dark = (accent_lum + 0.05) / (dark_lum + 0.05);
    let contrast_white = 1.05 / (accent_lum + 0.05);
    let on_accent = if contrast_dark > contrast_white {
        rgba_u8(14, 16, 21, 1.0)
    } else {
        rgba_u8(255, 255, 255, 1.0)
    };
    let soft_fill = if is_light {
        hsla(hue, sat * 0.85, 0.48, 0.12)
    } else {
        hsla(hue, sat * 0.85, 0.56, 0.14)
    };
    let sphere_hot = if is_light {
        hsla(hue, sat, 0.42, 1.0)
    } else {
        hsla(hue, (sat * 1.05).min(0.65), 0.68, 1.0)
    };
    AccentSpec {
        accent: hsla(hue, sat, light, 1.0),
        soft_fill,
        on_accent,
        sphere_hot,
    }
}

pub(crate) fn palette_wash_impl(
    pal: SmokedPalette,
    is_light: bool,
    surface_alpha: f32,
    sat_min: f32,
    sat_max: f32,
    dark_light: f32,
) -> Hsla {
    let (h_hi, s_hi, _) = rgb_to_hsl(pal.stops[2]);
    let (h_pri, s_pri, _) = rgb_to_hsl(pal.stops[0]);
    let (raw_hue, raw_sat) = if s_hi >= 0.08 {
        (h_hi, s_hi)
    } else {
        (h_pri, s_pri)
    };
    if raw_sat < 0.08 {
        return if is_light {
            rgba_u8(245, 246, 249, surface_alpha)
        } else {
            rgba_u8(40, 44, 56, surface_alpha)
        };
    }
    let hue = steer_hue(raw_hue);
    let sat = raw_sat.clamp(sat_min, sat_max);
    let light = if is_light { 0.88 } else { dark_light };
    hsla(hue, sat, light, surface_alpha)
}
