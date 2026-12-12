//! Visual language primitives: themes, 12 sphere modes, and smoked palettes.

/// Top-level client visual theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Default obsidian dark theme with graphite atmospheric smoke.
    #[default]
    Mono,
    /// Adaptive dark theme blending background smoke toward the playing album.
    Song,
    /// Cool pearl-fog light theme with subtle mist clouds.
    Light,
}

impl ThemeMode {
    /// All supported theme modes in UI order.
    pub const ALL: [Self; 3] = [Self::Mono, Self::Song, Self::Light];

    /// Human-readable label shown in theme switches.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mono => "Mono",
            Self::Song => "Song",
            Self::Light => "Light",
        }
    }

    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Song => "song",
            Self::Light => "light",
        }
    }

    /// Parse a persisted theme mode key.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "mono" => Some(Self::Mono),
            "song" => Some(Self::Song),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

/// All 12 operational and recovery animation states of the 3D matrix sphere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SphereMode {
    /// Active audio playback: calm equatorial shimmer wave.
    Playing,
    /// Active search query: sweeping radar meridian arc.
    Searching,
    /// Library scan running: vertical latitude scan pass.
    Scanning,
    /// Delta sync or reconnect: counter-rotating twin rings.
    Syncing,
    /// Live transcode fallback: compact rhythmic compression pulse.
    Transcoding,
    /// Audio feature analysis: harmonic lattice shimmer.
    Analyzing,
    /// Idle / paused at rest: slow serene orbital drift.
    #[default]
    Exploring,
    /// Building radio / smart mix: converging spiral constellation.
    Composing,
    /// Server unreachable: split hemispheres pulsing slow beacon.
    Offline,
    /// Session expired / device revoked / TLS prompt: tight oscillating diamond lattice.
    Locked,
    /// 404 / moved album / empty search: slowly drifting scattered constellation.
    Drifting,
    /// Offline track caching: cascading downward stream.
    Downloading,
}

impl SphereMode {
    /// All 12 operational and ambient sphere modes in canonical order.
    pub const ALL: [Self; 12] = [
        Self::Playing,
        Self::Searching,
        Self::Scanning,
        Self::Syncing,
        Self::Transcoding,
        Self::Analyzing,
        Self::Exploring,
        Self::Composing,
        Self::Offline,
        Self::Locked,
        Self::Drifting,
        Self::Downloading,
    ];

    /// Stable lowercase identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Searching => "searching",
            Self::Scanning => "scanning",
            Self::Syncing => "syncing",
            Self::Transcoding => "transcoding",
            Self::Analyzing => "analyzing",
            Self::Exploring => "exploring",
            Self::Composing => "composing",
            Self::Offline => "offline",
            Self::Locked => "locked",
            Self::Drifting => "drifting",
            Self::Downloading => "downloading",
        }
    }

    /// Short display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Searching => "Searching",
            Self::Scanning => "Scanning",
            Self::Syncing => "Syncing",
            Self::Transcoding => "Transcoding",
            Self::Analyzing => "Analyzing",
            Self::Exploring => "Exploring",
            Self::Composing => "Composing",
            Self::Offline => "Offline",
            Self::Locked => "Locked",
            Self::Drifting => "Drifting",
            Self::Downloading => "Downloading",
        }
    }
}

/// 8-bit sRGB color triplet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Construct an RGB triplet.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Three-stop smoked atmospheric palette used by `AmbientField` in `Song` mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SmokedPalette {
    /// Three drifting blob colors.
    pub stops: [Rgb; 3],
}

impl SmokedPalette {
    /// Construct a 3-stop palette.
    pub const fn new(primary: Rgb, secondary: Rgb, highlight: Rgb) -> Self {
        Self {
            stops: [primary, secondary, highlight],
        }
    }

    /// Default obsidian carbon smoke palette (`Mono`).
    pub const MONO_DARK: Self = Self::new(
        Rgb::new(28, 28, 28),
        Rgb::new(14, 14, 14),
        Rgb::new(42, 42, 42),
    );

    /// Cool slate-violet smoke behind the `Mono` shell.
    pub const OBSIDIAN: Self = Self::new(
        Rgb::new(66, 64, 108),
        Rgb::new(16, 17, 23),
        Rgb::new(58, 55, 76),
    );

    /// Default cool pearl-fog mist palette (`Light`).
    pub const MONO_LIGHT: Self = Self::new(
        Rgb::new(241, 242, 245),
        Rgb::new(247, 248, 250),
        Rgb::new(236, 238, 244),
    );

    /// Refine dark Aura stops by steering muddy yellow-olive hues toward amber
    /// or teal, flooring chroma to prevent dull khaki washes, and capping
    /// lightness so vivid covers glow cleanly behind opaque cards.
    #[must_use]
    pub fn velvet(self) -> Self {
        let (h_hi, s_hi, _) = rgb_to_hsl(self.stops[2]);
        let (h_pri, s_pri, _) = rgb_to_hsl(self.stops[0]);
        let anchor_hue = if s_hi >= 0.08 {
            Some(steer_hue(h_hi))
        } else if s_pri >= 0.08 {
            Some(steer_hue(h_pri))
        } else {
            None
        };
        Self::new(
            velvet_stop(self.stops[0], anchor_hue, 0.10, 0.26),
            velvet_stop(self.stops[1], anchor_hue, 0.10, 0.26),
            velvet_stop(self.stops[2], anchor_hue, 0.18, 0.32),
        )
    }
}

/// Steer muddy yellow-olive hues (`0.13..=0.32`) toward warm amber (`0.08`) or
/// deep teal (`0.42`).
pub fn steer_hue(raw_hue: f32) -> f32 {
    if (0.13..=0.32).contains(&raw_hue) {
        if raw_hue < 0.21 { 0.08 } else { 0.42 }
    } else {
        raw_hue
    }
}

/// Convert an 8-bit sRGB triplet to normalized `(hue, saturation, lightness)`
/// in `0.0..=1.0`.
pub fn rgb_to_hsl(rgb: Rgb) -> (f32, f32, f32) {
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

/// Convert normalized `(hue, saturation, lightness)` in `0.0..=1.0` to
/// normalized `(r, g, b)` channels in `0.0..=1.0`.
pub fn hsl_to_rgb(hue_norm: f32, sat: f32, light: f32) -> (f32, f32, f32) {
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

fn velvet_stop(stop: Rgb, anchor_hue: Option<f32>, min_light: f32, max_light: f32) -> Rgb {
    let (raw_hue, raw_sat, raw_light) = rgb_to_hsl(stop);
    if raw_sat < 0.08 {
        return stop;
    }
    let hue = if (0.13..=0.32).contains(&raw_hue) {
        anchor_hue.unwrap_or_else(|| steer_hue(raw_hue))
    } else {
        raw_hue
    };
    let sat = raw_sat.clamp(0.38, 0.62);
    let light = raw_light.clamp(min_light, max_light);
    let (red, green, blue) = hsl_to_rgb(hue, sat, light);
    Rgb::new(chan_u8(red), chan_u8(green), chan_u8(blue))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "normalized channel is clamped to 0.0..=1.0 before scaling to u8"
)]
fn chan_u8(unit: f32) -> u8 {
    (unit.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velvet_steers_olive_and_preserves_neutral_gray() {
        let olive = SmokedPalette::new(
            Rgb::new(72, 68, 28),
            Rgb::new(38, 36, 22),
            Rgb::new(148, 138, 42),
        );
        let refined = olive.velvet();
        for stop in refined.stops {
            let (h, s, _) = rgb_to_hsl(stop);
            assert!(
                !(0.13..=0.32).contains(&h),
                "olive stop {stop:?} kept muddy hue {h}"
            );
            // Allow 1-LSB 8-bit RGB quantization slack on dark stops (L ~ 0.12).
            assert!(
                s >= 0.36,
                "velvet stop {stop:?} saturation {s} fell below chroma floor"
            );
        }

        let gray = SmokedPalette::new(
            Rgb::new(30, 30, 30),
            Rgb::new(20, 20, 20),
            Rgb::new(80, 80, 80),
        );
        assert_eq!(gray.velvet(), gray);

        let sepia = SmokedPalette::new(
            Rgb::new(140, 110, 70),
            Rgb::new(48, 56, 30),
            Rgb::new(205, 170, 110),
        );
        let unified = sepia.velvet();
        let hues: Vec<f32> = unified.stops.iter().map(|s| rgb_to_hsl(*s).0).collect();
        for pair in [(hues[0], hues[1]), (hues[0], hues[2]), (hues[1], hues[2])] {
            let diff = (pair.0 - pair.1).abs();
            let circ = diff.min(1.0 - diff);
            assert!(
                circ <= 0.03,
                "monochrome sepia stops split apart around the wheel: {hues:?}"
            );
        }
    }
}
