//! Lumina Stage translucent glass visual tokens for `Mono`, `Song`, and `Light` themes.

use gpui::{Background, Hsla, Rgba, hsla, linear_color_stop, linear_gradient};
use timbre_client_kernel::{Rgb, SmokedPalette, ThemeMode};

/// Translucent glass chrome and single-family satin accent tokens floated over
/// the blurred atmospheric canvas.
#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    /// Root fallback backdrop color behind translucent surfaces.
    pub backdrop: Hsla,
    /// Left sidebar and right drawer translucent fill.
    pub pane_sidebar: Hsla,
    /// Subtle translucent fill for secondary surfaces.
    pub pane_subtle: Hsla,
    /// Card and control surface translucent fill.
    pub pane_card: Hsla,
    /// Main workspace stage tint (transparent on Dark Glass, soft frost on Light Glass).
    pub pane_stage: Hsla,
    /// Bottom transport bar translucent fill.
    pub pane_transport: Hsla,
    /// Elevated opaque popover and dialog surface preventing background bleed.
    pub pane_popover: Hsla,
    /// Standard 1px architectural hairline.
    pub line: Hsla,
    /// Emphasized 1px hairline for active controls.
    pub line_hi: Hsla,
    /// Subtle inner top specular edge highlight.
    pub spec_top: Hsla,
    /// Inactive track color for timeline scrubber and volume slider.
    pub scrubber_track: Hsla,
    /// Primary foreground ink.
    pub ink_primary: Hsla,
    /// Secondary metadata ink.
    pub ink_secondary: Hsla,
    /// Faint structural ink.
    pub ink_faint: Hsla,
    /// Mid-tone single-family satin accent color.
    pub accent: Hsla,
    /// Top-left gradient stop for primary satin CTA buttons.
    pub accent_start: Hsla,
    /// Bottom-right gradient stop for primary satin CTA buttons.
    pub accent_end: Hsla,
    /// Soft tinted background fill for active track and queue rows.
    pub accent_soft_fill: Hsla,
    /// Ink painted over primary satin accent controls.
    pub on_accent: Hsla,
    /// Muted coral-rose tint for starred favorite hearts.
    pub heart_active: Hsla,
    /// Base tile ink for the 3D matrix sphere.
    pub sphere_ink: Hsla,
    /// Highlight tile ink for active sphere wave crests.
    pub sphere_hot: Hsla,
    /// Hover fill on selectable rows and buttons.
    pub hover_fill: Hsla,
    /// Active fill on selected nav items and tabs.
    pub active_fill: Hsla,
}

impl ThemeTokens {
    /// Two-stop 135-degree satin gradient background for primary CTA controls.
    pub fn cta_background(self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(self.accent_start, 0.0),
            linear_color_stop(self.accent_end, 1.0),
        )
    }
}

#[derive(Clone, Copy)]
struct AccentSatin {
    mid: Hsla,
    start: Hsla,
    end: Hsla,
    soft_fill: Hsla,
    sphere_hot: Hsla,
}

fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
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
        return (0.61, 0.0, light);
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

fn calm_slate_satin(is_light: bool) -> AccentSatin {
    let hue = 0.61_f32;
    let sat = 0.22_f32;
    if is_light {
        AccentSatin {
            mid: rgba_u8(102, 114, 142, 1.0),
            start: rgba_u8(116, 128, 156, 1.0),
            end: rgba_u8(90, 102, 128, 1.0),
            soft_fill: hsla(hue, sat, 0.50, 0.13),
            sphere_hot: rgba_u8(102, 114, 142, 1.0),
        }
    } else {
        AccentSatin {
            mid: rgba_u8(112, 126, 156, 1.0),
            start: rgba_u8(104, 118, 148, 1.0),
            end: rgba_u8(82, 95, 122, 1.0),
            soft_fill: hsla(hue, sat, 0.54, 0.16),
            sphere_hot: rgba_u8(152, 166, 196, 1.0),
        }
    }
}

fn derive_satin_accent(
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    is_light: bool,
) -> AccentSatin {
    if theme == ThemeMode::Mono {
        return calm_slate_satin(is_light);
    }
    let Some(pal) = song_palette else {
        return calm_slate_satin(is_light);
    };
    let (h_hi, s_hi, _) = rgb_to_hsl(pal.stops[2]);
    let (h_pri, s_pri, _) = rgb_to_hsl(pal.stops[0]);
    let (raw_hue, raw_sat) = if s_hi >= 0.08 {
        (h_hi, s_hi)
    } else if s_pri >= 0.08 {
        (h_pri, s_pri)
    } else {
        return calm_slate_satin(is_light);
    };

    // Steer murky yellow-olive hues into warm terracotta or cool sage satin.
    let hue = if (0.13..=0.32).contains(&raw_hue) {
        if raw_hue < 0.21 { 0.08 } else { 0.42 }
    } else {
        raw_hue
    };

    // Keep album accents in a calm single-family muted satin band (never neon).
    let sat = raw_sat.clamp(0.28, 0.44);
    let end_sat = (sat * 1.04).min(0.46);
    if is_light {
        AccentSatin {
            mid: hsla(hue, sat, 0.49, 1.0),
            start: hsla(hue, sat, 0.53, 1.0),
            end: hsla(hue, end_sat, 0.44, 1.0),
            soft_fill: hsla(hue, sat * 0.9, 0.52, 0.14),
            sphere_hot: hsla(hue, (sat * 1.08).min(0.50), 0.48, 1.0),
        }
    } else {
        AccentSatin {
            mid: hsla(hue, sat, 0.54, 1.0),
            start: hsla(hue, sat, 0.56, 1.0),
            end: hsla(hue, end_sat, 0.46, 1.0),
            soft_fill: hsla(hue, sat * 0.9, 0.54, 0.16),
            sphere_hot: hsla(hue, (sat * 1.10).min(0.52), 0.61, 1.0),
        }
    }
}

/// Return Lumina Stage tokens for `theme` without an active song palette.
pub fn tokens_for(theme: ThemeMode) -> ThemeTokens {
    tokens_for_with_palette(theme, None)
}

/// Return Lumina Stage tokens for `theme`, adapting the single-family satin
/// accent smoothly from `song_palette` when `theme` is `Song` or `Light`.
pub fn tokens_for_with_palette(
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
) -> ThemeTokens {
    let is_light = theme == ThemeMode::Light;
    let accent = derive_satin_accent(theme, song_palette, is_light);
    if is_light {
        ThemeTokens {
            backdrop: rgba_u8(239, 242, 248, 1.0),
            pane_sidebar: rgba_u8(240, 243, 249, 0.78),
            pane_subtle: rgba_u8(255, 255, 255, 0.50),
            pane_card: rgba_u8(255, 255, 255, 0.74),
            pane_stage: rgba_u8(255, 255, 255, 0.56),
            pane_transport: rgba_u8(247, 249, 252, 0.88),
            pane_popover: rgba_u8(250, 251, 254, 0.97),
            line: rgba_u8(20, 25, 38, 0.09),
            line_hi: rgba_u8(20, 25, 38, 0.16),
            spec_top: rgba_u8(255, 255, 255, 0.92),
            scrubber_track: rgba_u8(20, 25, 38, 0.11),
            ink_primary: rgba_u8(28, 32, 42, 1.0),
            ink_secondary: rgba_u8(70, 78, 96, 1.0),
            ink_faint: rgba_u8(98, 108, 126, 1.0),
            accent: accent.mid,
            accent_start: accent.start,
            accent_end: accent.end,
            accent_soft_fill: accent.soft_fill,
            on_accent: rgba_u8(255, 255, 255, 1.0),
            heart_active: rgba_u8(212, 93, 99, 1.0),
            sphere_ink: rgba_u8(34, 39, 52, 1.0),
            sphere_hot: accent.sphere_hot,
            hover_fill: rgba_u8(20, 25, 38, 0.05),
            active_fill: rgba_u8(255, 255, 255, 0.90),
        }
    } else {
        ThemeTokens {
            backdrop: rgba_u8(15, 18, 26, 1.0),
            pane_sidebar: rgba_u8(18, 21, 30, 0.56),
            pane_subtle: rgba_u8(255, 255, 255, 0.032),
            pane_card: rgba_u8(255, 255, 255, 0.055),
            pane_stage: rgba_u8(0, 0, 0, 0.0),
            pane_transport: rgba_u8(16, 19, 28, 0.72),
            pane_popover: rgba_u8(20, 23, 33, 0.96),
            line: rgba_u8(255, 255, 255, 0.08),
            line_hi: rgba_u8(255, 255, 255, 0.15),
            spec_top: rgba_u8(255, 255, 255, 0.13),
            scrubber_track: rgba_u8(255, 255, 255, 0.12),
            ink_primary: rgba_u8(236, 239, 245, 1.0),
            ink_secondary: rgba_u8(148, 156, 173, 1.0),
            ink_faint: rgba_u8(104, 112, 132, 1.0),
            accent: accent.mid,
            accent_start: accent.start,
            accent_end: accent.end,
            accent_soft_fill: accent.soft_fill,
            on_accent: rgba_u8(247, 248, 251, 1.0),
            heart_active: rgba_u8(224, 122, 122, 1.0),
            sphere_ink: rgba_u8(228, 232, 242, 1.0),
            sphere_hot: accent.sphere_hot,
            hover_fill: rgba_u8(255, 255, 255, 0.065),
            active_fill: rgba_u8(255, 255, 255, 0.11),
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
    let t = illumination.clamp(0.0, 1.0);
    let alpha = (line_alpha * edge_alpha).clamp(0.0, 1.0);
    match theme {
        ThemeMode::Mono | ThemeMode::Song => {
            let lightness = 0.62 + 0.34 * t;
            hsla(0.62, 0.09 * (1.0 - t), lightness, alpha * (0.42 + 0.58 * t))
        }
        ThemeMode::Light => {
            let lightness = 0.38 - 0.27 * t;
            hsla(0.62, 0.10 * (1.0 - t), lightness, alpha * (0.45 + 0.55 * t))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_and_song_share_chrome_while_light_inverts_ink_polarity() {
        let mono = tokens_for(ThemeMode::Mono);
        let song = tokens_for(ThemeMode::Song);
        let light = tokens_for(ThemeMode::Light);

        assert_eq!(mono.ink_primary, song.ink_primary);
        assert_eq!(mono.accent, song.accent);
        assert!(mono.ink_primary.l > 0.9);
        assert!(light.ink_primary.l < 0.15);
        assert!(mono.pane_subtle.a < mono.pane_sidebar.a);
        assert!(light.pane_subtle.a < light.pane_sidebar.a);
        assert!(mono.pane_popover.a >= 0.95);
        assert!(light.pane_popover.a >= 0.95);

        let dim = lyric_word_color(ThemeMode::Mono, 0.0, 1.0, 1.0);
        let lit = lyric_word_color(ThemeMode::Mono, 1.0, 1.0, 1.0);
        assert!(lit.l > dim.l);
        assert!(lit.a > dim.a);
    }

    #[test]
    fn adaptive_satin_accent_stays_muted_in_song_and_ignores_palette_in_mono() {
        let warm_pal = SmokedPalette::new(
            Rgb::new(112, 48, 28),
            Rgb::new(40, 28, 32),
            Rgb::new(220, 96, 54),
        );
        let mono_with_pal = tokens_for_with_palette(ThemeMode::Mono, Some(warm_pal));
        assert_eq!(mono_with_pal.accent, tokens_for(ThemeMode::Mono).accent);

        let song_with_pal = tokens_for_with_palette(ThemeMode::Song, Some(warm_pal));
        assert_ne!(song_with_pal.accent, mono_with_pal.accent);
        assert!(song_with_pal.accent.s <= 0.46);
        assert!(song_with_pal.accent.s >= 0.25);
        assert!(song_with_pal.accent_soft_fill.a < 0.25);
        assert!(song_with_pal.heart_active.h < 0.1 || song_with_pal.heart_active.h > 0.9);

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
