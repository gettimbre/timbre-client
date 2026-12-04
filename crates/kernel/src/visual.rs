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
    /// All 12 modes in Round 5 order.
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

    /// Default obsidian graphite smoke palette (`Mono`).
    pub const MONO_DARK: Self = Self::new(
        Rgb::new(54, 58, 68),
        Rgb::new(36, 38, 46),
        Rgb::new(78, 82, 94),
    );

    /// Default cool pearl-fog mist palette (`Light`).
    pub const MONO_LIGHT: Self = Self::new(
        Rgb::new(214, 218, 228),
        Rgb::new(228, 231, 238),
        Rgb::new(196, 202, 216),
    );
}
