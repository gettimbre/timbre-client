//! HSL/sRGB color math, WCAG relative luminance contrast, Aura accent
//! derivation, and gradient wash helpers for `crate::theme`.

use gpui::{Hsla, Rgba, hsla};
use timbre_client_kernel::{SmokedPalette, ThemeMode, hsl_to_rgb, rgb_to_hsl, steer_hue};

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
        let ink = rgba_u8(245, 245, 245, 1.0);
        AccentSpec {
            accent: ink,
            soft_fill: hsla(0.0, 0.0, 1.0, 0.08),
            on_accent: rgba_u8(14, 14, 14, 1.0),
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
    let dark_lum = relative_luminance_rgb(14.0 / 255.0, 14.0 / 255.0, 14.0 / 255.0);
    let contrast_dark = (accent_lum + 0.05) / (dark_lum + 0.05);
    let contrast_white = 1.05 / (accent_lum + 0.05);
    let on_accent = if contrast_dark > contrast_white {
        rgba_u8(14, 14, 14, 1.0)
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
    let pal = if is_light { pal } else { pal.velvet() };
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
            rgba_u8(38, 38, 38, surface_alpha)
        };
    }
    let hue = steer_hue(raw_hue);
    let sat = raw_sat.clamp(sat_min, sat_max);
    let light = if is_light { 0.88 } else { dark_light };
    hsla(hue, sat, light, surface_alpha)
}
