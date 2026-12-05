//! Round 5 visual tokens for `Mono`, `Song`, and `Light` themes.

use gpui::{Hsla, Rgba, hsla};
use timbre_client_kernel::ThemeMode;

/// Flat monochrome chrome tokens floated over the living atmospheric canvas.
#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    /// Root backdrop fill behind the ambient atmospheric canvas.
    pub backdrop: Hsla,
    /// Sidebar and secondary drawer translucent fill.
    pub pane_sidebar: Hsla,
    /// Subtle translucent fill for the split library browser column.
    pub pane_subtle: Hsla,
    /// Card and control surface translucent fill.
    pub pane_card: Hsla,
    /// Bottom transport bar translucent fill.
    pub pane_transport: Hsla,
    /// Elevated opaque popover and dialog surface preventing background bleed.
    pub pane_popover: Hsla,
    /// Standard 1px architectural hairline.
    pub line: Hsla,
    /// Emphasized 1px hairline for active controls.
    pub line_hi: Hsla,
    /// Primary foreground ink.
    pub ink_primary: Hsla,
    /// Secondary metadata ink.
    pub ink_secondary: Hsla,
    /// Faint structural ink.
    pub ink_faint: Hsla,
    /// Solid monochrome accent fill for primary hardware-key buttons.
    pub accent: Hsla,
    /// Ink painted over solid accent controls.
    pub on_accent: Hsla,
    /// Base tile ink for the 3D matrix sphere.
    pub sphere_ink: Hsla,
    /// Highlight tile ink for active sphere wave crests.
    pub sphere_hot: Hsla,
    /// Hover fill on selectable rows and buttons.
    pub hover_fill: Hsla,
    /// Active fill on selected rows and buttons.
    pub active_fill: Hsla,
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

/// Return Round 5 tokens for `theme`.
///
/// `Mono` and `Song` share identical dry monochrome chrome; album color lives
/// exclusively in `AmbientGradientElement`.
pub fn tokens_for(theme: ThemeMode) -> ThemeTokens {
    match theme {
        ThemeMode::Mono | ThemeMode::Song => ThemeTokens {
            backdrop: rgba_u8(9, 10, 13, 1.0),
            pane_sidebar: rgba_u8(10, 11, 15, 0.44),
            pane_subtle: rgba_u8(10, 11, 15, 0.22),
            pane_card: rgba_u8(14, 15, 20, 0.54),
            pane_transport: rgba_u8(9, 10, 14, 0.78),
            pane_popover: rgba_u8(15, 16, 22, 0.96),
            line: rgba_u8(244, 244, 246, 0.09),
            line_hi: rgba_u8(244, 244, 246, 0.20),
            ink_primary: rgba_u8(244, 244, 246, 1.0),
            ink_secondary: rgba_u8(160, 162, 174, 1.0),
            ink_faint: rgba_u8(99, 101, 116, 1.0),
            accent: rgba_u8(244, 244, 246, 1.0),
            on_accent: rgba_u8(9, 10, 13, 1.0),
            sphere_ink: rgba_u8(214, 216, 224, 1.0),
            sphere_hot: rgba_u8(255, 255, 255, 1.0),
            hover_fill: rgba_u8(244, 244, 246, 0.045),
            active_fill: rgba_u8(244, 244, 246, 0.08),
        },
        ThemeMode::Light => ThemeTokens {
            backdrop: rgba_u8(237, 240, 245, 1.0),
            pane_sidebar: rgba_u8(248, 249, 252, 0.44),
            pane_subtle: rgba_u8(248, 249, 252, 0.24),
            pane_card: rgba_u8(255, 255, 255, 0.62),
            pane_transport: rgba_u8(246, 247, 251, 0.80),
            pane_popover: rgba_u8(250, 251, 254, 0.98),
            line: rgba_u8(16, 17, 22, 0.10),
            line_hi: rgba_u8(16, 17, 22, 0.20),
            ink_primary: rgba_u8(16, 17, 22, 1.0),
            ink_secondary: rgba_u8(84, 87, 100, 1.0),
            ink_faint: rgba_u8(130, 134, 148, 1.0),
            accent: rgba_u8(16, 17, 22, 1.0),
            on_accent: rgba_u8(248, 249, 252, 1.0),
            sphere_ink: rgba_u8(24, 25, 32, 1.0),
            sphere_hot: rgba_u8(0, 0, 0, 1.0),
            hover_fill: rgba_u8(16, 17, 22, 0.045),
            active_fill: rgba_u8(16, 17, 22, 0.085),
        },
    }
}

/// Interpolate a monochrome lyric word color between resting and illuminated
/// states, multiplied by viewport edge opacity.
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
            let lightness = 0.62 + 0.36 * t;
            hsla(0.64, 0.05 * (1.0 - t), lightness, alpha * (0.38 + 0.62 * t))
        }
        ThemeMode::Light => {
            let lightness = 0.38 - 0.32 * t;
            hsla(0.64, 0.06 * (1.0 - t), lightness, alpha * (0.42 + 0.58 * t))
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
}
