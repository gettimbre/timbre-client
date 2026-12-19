//! Obsidian Glass tokens for Pure, Aura, and Light themes: translucent
//! achromatic layers over the ambient shell, hierarchy carried by ink brightness.

use crate::theme_color::{derive_accent, palette_wash_impl, rgba_u8};
use gpui::{Hsla, hsla};
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Neutral glass surface, hairline, control, ink, and accent tokens.
#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    /// Translucent glass fill of the content card and the floating player bar.
    pub surface: Hsla,
    /// Brighter top edge of the glass fill, faded into `surface`.
    pub surface_hi: Hsla,
    /// Opaque approximation of `surface` over the shell for transition veils and knobs.
    pub veil: Hsla,
    /// Single subtle 1px architectural hairline around the content card and cover edges.
    pub surface_line: Hsla,
    /// Neutral 1px outline drawn inside cover art.
    pub image_outline: Hsla,
    /// Peak of the 1px specular highlight along the top edge of glass surfaces.
    pub specular: Hsla,
    /// Top stop of the floating player bar fill, a step lighter than `surface_hi`.
    pub bar_top: Hsla,
    /// Borderless control background fill (search trigger, hero buttons, inputs).
    pub control_fill: Hsla,
    /// Hover fill on selectable rows and borderless icon controls.
    pub hover_fill: Hsla,
    /// Active fill on selected nav items, rail rows, and pressed controls.
    pub active_fill: Hsla,
    /// Elevated opaque popover and dialog surface preventing background bleed.
    pub pane_popover: Hsla,
    /// Inactive track color for timeline scrubber and volume slider.
    pub scrubber_track: Hsla,
    /// Primary foreground ink.
    pub ink_primary: Hsla,
    /// Secondary metadata ink.
    pub ink_secondary: Hsla,
    /// Faint structural ink reserved for counts and durations.
    pub ink_faint: Hsla,
    /// Solid primary CTA and active indicator accent color.
    pub accent: Hsla,
    /// Soft tinted background fill for active track and queue rows.
    pub accent_soft_fill: Hsla,
    /// Ink painted over solid accent controls.
    pub on_accent: Hsla,
    /// Muted coral-rose tint for starred favorite hearts.
    pub heart_active: Hsla,
    /// Base tile ink for the 3D matrix sphere.
    pub sphere_ink: Hsla,
    /// Highlight tile ink for active sphere wave crests.
    pub sphere_hot: Hsla,
}

/// Compute the top gradient stop for Expand's Aura glow at constant alpha.
pub(crate) fn palette_wash_top(pal: SmokedPalette, is_light: bool, surface_alpha: f32) -> Hsla {
    palette_wash_impl(pal, is_light, surface_alpha, 0.32, 0.52, 0.22)
}

/// Compute the top gradient stop for Album Detail's Aura wash at constant alpha.
pub(crate) fn palette_detail_wash_top(
    pal: SmokedPalette,
    is_light: bool,
    surface_alpha: f32,
) -> Hsla {
    palette_wash_impl(pal, is_light, surface_alpha, 0.40, 0.55, 0.21)
}

/// Return visual tokens for `theme` without an active song palette.
pub fn tokens_for(theme: ThemeMode) -> ThemeTokens {
    tokens_for_with_palette(theme, None)
}

/// Return visual tokens for `theme`, deriving Aura accent from `song_palette`
/// when `theme` is `Song` or `Light` and real cover art is available.
pub fn tokens_for_with_palette(
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
) -> ThemeTokens {
    let is_light = theme == ThemeMode::Light;
    let accent = derive_accent(theme, song_palette, is_light);
    if is_light {
        ThemeTokens {
            surface: hsla(0.0, 0.0, 1.0, 0.58),
            surface_hi: hsla(0.0, 0.0, 1.0, 0.74),
            veil: rgba_u8(249, 250, 252, 1.0),
            surface_line: hsla(0.0, 0.0, 0.0, 0.06),
            image_outline: hsla(0.0, 0.0, 0.0, 0.10),
            specular: hsla(0.0, 0.0, 1.0, 0.95),
            bar_top: hsla(0.0, 0.0, 1.0, 0.86),
            control_fill: hsla(0.0, 0.0, 0.0, 0.04),
            hover_fill: hsla(0.0, 0.0, 0.0, 0.04),
            active_fill: hsla(0.0, 0.0, 0.0, 0.065),
            pane_popover: rgba_u8(250, 251, 253, 1.0),
            scrubber_track: hsla(0.0, 0.0, 0.0, 0.10),
            ink_primary: rgba_u8(21, 23, 28, 1.0),
            ink_secondary: rgba_u8(96, 101, 112, 1.0),
            ink_faint: rgba_u8(146, 151, 160, 1.0),
            accent: accent.accent,
            accent_soft_fill: accent.soft_fill,
            on_accent: accent.on_accent,
            heart_active: rgba_u8(212, 93, 99, 1.0),
            sphere_ink: rgba_u8(28, 32, 40, 1.0),
            sphere_hot: accent.sphere_hot,
        }
    } else {
        ThemeTokens {
            surface: hsla(0.0, 0.0, 1.0, 0.05),
            surface_hi: hsla(0.0, 0.0, 1.0, 0.085),
            veil: rgba_u8(26, 26, 34, 1.0),
            surface_line: hsla(0.0, 0.0, 1.0, 0.075),
            image_outline: hsla(0.0, 0.0, 1.0, 0.10),
            specular: hsla(0.0, 0.0, 1.0, 0.30),
            bar_top: hsla(0.0, 0.0, 1.0, 0.12),
            control_fill: hsla(0.0, 0.0, 1.0, 0.05),
            hover_fill: hsla(0.0, 0.0, 1.0, 0.045),
            active_fill: hsla(0.0, 0.0, 1.0, 0.08),
            pane_popover: rgba_u8(36, 36, 36, 1.0),
            scrubber_track: hsla(0.0, 0.0, 1.0, 0.12),
            ink_primary: rgba_u8(245, 245, 245, 1.0),
            ink_secondary: rgba_u8(153, 153, 153, 1.0),
            ink_faint: rgba_u8(107, 107, 107, 1.0),
            accent: accent.accent,
            accent_soft_fill: accent.soft_fill,
            on_accent: accent.on_accent,
            heart_active: rgba_u8(224, 122, 122, 1.0),
            sphere_ink: rgba_u8(235, 235, 235, 1.0),
            sphere_hot: accent.sphere_hot,
        }
    }
}

/// Interpolate a lyric word color between resting and illuminated states,
/// with optional vivid accent tinting for the `Kinetic` preset.
pub fn lyric_word_color_styled(
    theme: ThemeMode,
    accent: Option<Hsla>,
    vivid_accent: bool,
    illumination: f32,
    line_alpha: f32,
    edge_alpha: f32,
) -> Hsla {
    let t = illumination.clamp(0.0, 1.0);
    let alpha = (line_alpha * edge_alpha).clamp(0.0, 1.0);
    if vivid_accent && t > 0.01 {
        let base_a = alpha * (0.46 + 0.54 * t);
        if let Some(tint) = accent {
            return match theme {
                ThemeMode::Mono | ThemeMode::Song => {
                    let s = (tint.s * (0.35 + 0.65 * t)).clamp(0.0, 0.78);
                    let l = (0.72 + (tint.l.max(0.70) - 0.72) * t).clamp(0.68, 0.88);
                    hsla(tint.h, s, l, base_a)
                }
                ThemeMode::Light => {
                    let s = (tint.s * (0.30 + 0.70 * t)).clamp(0.0, 0.75);
                    let l = (0.34 + (tint.l.min(0.42) - 0.34) * t).clamp(0.24, 0.44);
                    hsla(tint.h, s, l, base_a)
                }
            };
        }
        return match theme {
            ThemeMode::Mono | ThemeMode::Song => hsla(0.58, 0.34 * t, 0.74 + 0.22 * t, base_a),
            ThemeMode::Light => hsla(0.60, 0.42 * t, 0.34 - 0.14 * t, base_a),
        };
    }
    match theme {
        ThemeMode::Mono | ThemeMode::Song => {
            let lightness = 0.72 + 0.26 * t;
            hsla(0.0, 0.0, lightness, alpha * (0.44 + 0.56 * t))
        }
        ThemeMode::Light => {
            let lightness = 0.34 - 0.26 * t;
            hsla(0.0, 0.0, lightness, alpha * (0.46 + 0.54 * t))
        }
    }
}

/// Interpolate a lyric word color between resting and illuminated states,
/// multiplied by viewport edge opacity.
pub fn lyric_word_color(
    theme: ThemeMode,
    illumination: f32,
    line_alpha: f32,
    edge_alpha: f32,
) -> Hsla {
    lyric_word_color_styled(theme, None, false, illumination, line_alpha, edge_alpha)
}

/// Subtle glyph-contour luminance painted directly with glyph outlines beneath
/// illuminated active words on dark themes (never a rectangular drop shadow).
/// Returns `None` in Light mode so paper-glass stays crisp.
pub fn lyric_word_glow_color(
    theme: ThemeMode,
    accent: Option<Hsla>,
    glow_strength: f32,
    edge_alpha: f32,
) -> Option<Hsla> {
    let s = (glow_strength * edge_alpha).clamp(0.0, 1.0);
    if s <= 0.02 {
        return None;
    }
    match theme {
        ThemeMode::Mono => Some(hsla(0.0, 0.0, 0.98, 0.048 * s)),
        ThemeMode::Song => {
            let tint = accent.unwrap_or_else(|| hsla(0.0, 0.0, 0.98, 1.0));
            Some(hsla(tint.h, tint.s * 0.52, tint.l.max(0.76), 0.068 * s))
        }
        ThemeMode::Light => None,
    }
}

/// Foreground ink color for interlude breathing dots.
pub fn lyric_dot_color(theme: ThemeMode, accent: Option<Hsla>, alpha: f32) -> Hsla {
    let a = alpha.clamp(0.0, 1.0);
    match theme {
        ThemeMode::Mono => hsla(0.0, 0.0, 0.94, a),
        ThemeMode::Song => {
            let tint = accent.unwrap_or_else(|| hsla(0.0, 0.0, 0.94, 1.0));
            hsla(tint.h, tint.s * 0.30, tint.l.max(0.84), a)
        }
        ThemeMode::Light => hsla(0.0, 0.0, 0.14, a * 0.85),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_kernel::Rgb;

    #[test]
    fn pure_and_aura_share_neutral_chrome_while_light_inverts_ink_polarity() {
        let pure = tokens_for(ThemeMode::Mono);
        let aura = tokens_for(ThemeMode::Song);
        let light = tokens_for(ThemeMode::Light);

        assert_eq!(pure.ink_primary, aura.ink_primary);
        assert_eq!(pure.surface, aura.surface);
        assert_eq!(pure.surface_line, aura.surface_line);
        assert_eq!(pure.control_fill, aura.control_fill);
        assert_eq!(pure.accent, aura.accent);
        assert_eq!(pure.accent, pure.ink_primary);
        assert!(pure.on_accent.l < 0.1);
        assert_eq!(light.accent, light.ink_primary);
        assert!(light.on_accent.l > 0.99);
        assert!(pure.ink_primary.l > 0.9);
        assert!(light.ink_primary.l < 0.15);
        assert!(pure.surface.a < 0.10);
        assert!(pure.surface_hi.a > pure.surface.a);
        assert!(light.surface.a < 0.80);
        assert!(pure.veil.a >= 0.99 && light.veil.a >= 0.99);
        assert!(pure.pane_popover.a >= 0.99);
        assert!(pure.pane_popover.l > pure.veil.l);
        assert!(light.pane_popover.a >= 0.99);

        let dim = lyric_word_color(ThemeMode::Mono, 0.0, 1.0, 1.0);
        let lit = lyric_word_color(ThemeMode::Mono, 1.0, 1.0, 1.0);
        assert!(lit.l > dim.l);
        assert!(lit.a > dim.a);
    }

    #[test]
    fn adaptive_aura_accent_clamps_saturation_steers_olive_and_falls_back_on_neutral() {
        let warm_pal = SmokedPalette::new(
            Rgb::new(112, 48, 28),
            Rgb::new(40, 28, 32),
            Rgb::new(220, 96, 54),
        );
        let pure_with_pal = tokens_for_with_palette(ThemeMode::Mono, Some(warm_pal));
        assert_eq!(pure_with_pal.accent, tokens_for(ThemeMode::Mono).accent);

        let aura_with_pal = tokens_for_with_palette(ThemeMode::Song, Some(warm_pal));
        assert_ne!(aura_with_pal.accent, pure_with_pal.accent);
        assert!(aura_with_pal.accent.s >= 0.39 && aura_with_pal.accent.s <= 0.61);
        assert!((aura_with_pal.accent.l - 0.64).abs() < 0.02);
        assert!(aura_with_pal.accent_soft_fill.a < 0.20);
        assert!(aura_with_pal.heart_active.h < 0.1 || aura_with_pal.heart_active.h > 0.9);

        let light_with_pal = tokens_for_with_palette(ThemeMode::Light, Some(warm_pal));
        assert!((light_with_pal.accent.l - 0.42).abs() < 0.02);
        assert!(light_with_pal.on_accent.l > 0.99);

        let tan_pal = SmokedPalette::new(
            Rgb::new(140, 102, 74),
            Rgb::new(62, 46, 36),
            Rgb::new(205, 160, 122),
        );
        let dark_tan = tokens_for_with_palette(ThemeMode::Song, Some(tan_pal));
        assert!((dark_tan.accent.l - 0.64).abs() < 0.02);
        assert!(
            dark_tan.on_accent.l < 0.1,
            "warm tan L=0.64 Aura accent must choose dark #0E1015 on_accent"
        );

        let deep_blue_pal = SmokedPalette::new(
            Rgb::new(24, 48, 120),
            Rgb::new(14, 24, 58),
            Rgb::new(42, 86, 198),
        );
        let light_blue = tokens_for_with_palette(ThemeMode::Light, Some(deep_blue_pal));
        assert!((light_blue.accent.l - 0.42).abs() < 0.02);
        assert!(
            light_blue.on_accent.l > 0.99,
            "deep blue L=0.42 Light accent must choose white #FFFFFF on_accent"
        );

        let gray_pal = SmokedPalette::new(
            Rgb::new(30, 30, 30),
            Rgb::new(20, 20, 20),
            Rgb::new(80, 80, 80),
        );
        let aura_gray = tokens_for_with_palette(ThemeMode::Song, Some(gray_pal));
        assert_eq!(aura_gray.accent, tokens_for(ThemeMode::Mono).accent);

        let muddy_olive = SmokedPalette::new(
            Rgb::new(72, 68, 28),
            Rgb::new(38, 36, 22),
            Rgb::new(148, 138, 42),
        );
        let steered = tokens_for_with_palette(ThemeMode::Song, Some(muddy_olive));
        assert!(
            !(0.13..=0.32).contains(&steered.accent.h),
            "muddy olive hue {} was not steered away",
            steered.accent.h
        );
    }
}
