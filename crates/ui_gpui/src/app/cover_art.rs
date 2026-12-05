//! Coverless-first deterministic Swiss/architectural generative sleeve art
//! system built directly on GPUI `canvas`, `paint_quad`, and `paint_path`.

use crate::app::cover_motifs::paint_sleeve_artwork;
use crate::theme::ThemeTokens;
use gpui::{
    BoxShadow, Div, FontWeight, Hsla, RenderImage, canvas, div, hsla, img, point, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::ThemeMode;

/// Deterministic generative visual parameters for one coverless album or track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SleeveSpec {
    pub(crate) motif: u8,
    pub(crate) hue_norm: f32,
    pub(crate) light_bias: f32,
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
        // Avalanche mix so sequential ids spread evenly across all 10 motifs.
        hash ^= hash >> 30;
        hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        hash ^= hash >> 27;
        hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
        hash ^= hash >> 31;

        let motif_hash = hash ^ (hash >> 17) ^ (hash >> 41);
        let motif = u8::try_from(motif_hash % 10).unwrap_or(0);
        let hue_deg = f32::from(u16::try_from((hash >> 8) % 360).unwrap_or(0));
        let light_step = f32::from(u8::try_from((hash >> 18) % 100).unwrap_or(50)) / 100.0;
        let variant = u8::try_from((hash >> 26) % 16).unwrap_or(0);
        Self {
            motif,
            hue_norm: hue_deg / 360.0,
            light_bias: light_step,
            variant,
            bits: hash,
        }
    }
}

/// Color palette derived deterministically for one generative sleeve.
#[derive(Clone, Copy)]
pub(crate) struct SleeveColors {
    pub(crate) surface: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) hairline: Hsla,
    pub(crate) ink: Hsla,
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

/// Render loaded cover artwork, or a deterministic Swiss geometric sleeve with
/// bare typographic monogram (`>= 48px`) when `art` is `None`.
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
    let border_col = if theme == ThemeMode::Light {
        hsla(0.63, 0.12, 0.14, 0.16)
    } else {
        tokens.line
    };
    let mut frame = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .overflow_hidden()
        .border_1()
        .border_color(border_col)
        .relative();

    if focal_shadow {
        let shadow_alpha = if theme == ThemeMode::Light {
            0.16
        } else {
            0.40
        };
        frame = frame.shadow(vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, shadow_alpha),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(28.0),
            spread_radius: px(0.0),
        }]);
    }

    if let Some(render_img) = art {
        return frame.child(
            img(render_img)
                .w(px(size_px))
                .h(px(size_px))
                .object_fit(gpui::ObjectFit::Cover),
        );
    }

    let spec = SleeveSpec::from_identity(album_id, title);
    let colors = sleeve_colors(spec, theme);
    let canvas_layer = canvas(
        |_, _, _| {},
        move |bounds, (), window, _cx| {
            paint_sleeve_artwork(bounds, spec, colors, window);
        },
    )
    .size_full();

    frame = frame.bg(colors.surface).child(canvas_layer);

    if size_px >= 48.0 {
        let monogram = sleeve_monogram(title);
        let font_px = if size_px >= 240.0 {
            34.0
        } else if size_px >= 136.0 {
            22.0
        } else if size_px >= 96.0 {
            16.0
        } else {
            13.0
        };
        let pad_px = if size_px >= 96.0 { 11.0 } else { 7.0 };
        frame = frame.child(
            div()
                .absolute()
                .bottom(px(pad_px))
                .left(px(pad_px + 2.0))
                .text_size(px(font_px))
                .line_height(px(font_px + 1.0))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.ink)
                .child(monogram),
        );
    }

    frame
}

fn sleeve_colors(spec: SleeveSpec, theme: ThemeMode) -> SleeveColors {
    match theme {
        ThemeMode::Light => {
            let l = 0.89 - spec.light_bias * 0.04;
            SleeveColors {
                surface: hsla(0.62, 0.18, l, 1.0),
                accent: hsla((spec.hue_norm + 0.08).fract(), 0.18, 0.50, 0.28),
                hairline: hsla(0.63, 0.14, 0.14, 0.24),
                ink: hsla(0.63, 0.18, 0.09, 0.88),
            }
        }
        // Mono and Song keep restrained smoked graphite sleeves so the living
        // ambient canvas carries album color mood rather than competing cards.
        ThemeMode::Mono | ThemeMode::Song => {
            let l = 0.11 + spec.light_bias * 0.04;
            SleeveColors {
                surface: hsla(spec.hue_norm, 0.05, l, 1.0),
                accent: hsla(spec.hue_norm, 0.10, 0.44, 0.34),
                hairline: hsla(0.64, 0.06, 0.90, 0.20),
                ink: hsla(0.66, 0.05, 0.95, 0.90),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn monogram_and_ten_motif_seed_are_deterministic_and_varied() {
        assert_eq!(sleeve_monogram("AM"), "AM");
        assert_eq!(sleeve_monogram("ASTROWORLD"), "AS");
        assert_eq!(sleeve_monogram("Best Of"), "BO");
        assert_eq!(sleeve_monogram("good kid mAAd city"), "GK");
        assert_eq!(sleeve_monogram("In Rainbows"), "IR");
        assert_eq!(sleeve_monogram(""), "TM");

        let a1 = SleeveSpec::from_identity("alb-1", "AM");
        let a2 = SleeveSpec::from_identity("alb-1", "AM");
        assert_eq!(a1, a2);

        let mut seen_motifs = HashSet::new();
        for idx in 0..40_u32 {
            let spec = SleeveSpec::from_identity(&format!("alb-{idx}"), &format!("Album {idx}"));
            assert!(spec.motif < 10);
            let _ = seen_motifs.insert(spec.motif);
        }
        assert!(seen_motifs.len() >= 8);
    }
}
