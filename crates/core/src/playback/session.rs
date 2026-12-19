//! Persisted playback session snapshot types (`SessionState`, `RightTab`).

use crate::lyrics_motion::LyricsMotionPreset;
use crate::queue::RepeatMode;
use crate::ui_scale::UiScale;
use timbre_client_kernel::{ReplayGainMode, ServerId, ThemeMode, TrackId};

/// Active tab inside the right workspace drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RightTab {
    /// Active play queue and Up Next list.
    #[default]
    Queue,
    /// Word-synced living lyrics pane.
    Lyrics,
}

impl RightTab {
    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Lyrics => "lyrics",
        }
    }

    /// Display label shown in the segmented switcher.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queue => "Queue",
            Self::Lyrics => "Lyrics",
        }
    }

    /// Parse a persisted right-drawer tab key.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "queue" => Some(Self::Queue),
            "lyrics" => Some(Self::Lyrics),
            _ => None,
        }
    }
}

impl RepeatMode {
    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }

    /// Short display label for transport controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::All => "All",
            Self::One => "One",
        }
    }

    /// Parse a persisted repeat mode key.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "off" => Some(Self::Off),
            "all" => Some(Self::All),
            "one" => Some(Self::One),
            _ => None,
        }
    }
}

/// Persisted playback and workspace layout state across application restarts.
#[expect(
    clippy::struct_excessive_bools,
    reason = "persisted session snapshot holds independent playback and UI toggle preferences"
)]
#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    /// Last active server profile id.
    pub server_id: Option<ServerId>,
    /// Ordered queue track ids.
    pub queue: Vec<TrackId>,
    /// Active index in `queue`.
    pub current_index: Option<usize>,
    /// Playhead offset in milliseconds.
    pub position_ms: u64,
    /// Whether non-destructive shuffle is enabled.
    pub shuffle: bool,
    /// `queue` indices in their unshuffled order; empty when not shuffled.
    pub original_order: Vec<usize>,
    /// Repeat mode (`Off`, `All`, `One`).
    pub repeat: RepeatMode,
    /// Linear UI volume in `0.0..=1.0`.
    pub volume: f32,
    /// Active visual theme.
    pub theme: ThemeMode,
    /// Whether the left sidebar is open.
    pub sidebar_open: bool,
    /// Whether the right drawer is open.
    pub right_drawer_open: bool,
    /// Active right drawer tab (`Queue` or `Lyrics`).
    pub right_tab: RightTab,
    /// Persisted preferred audio output device id (`None` = OS default).
    pub output_device_id: Option<String>,
    /// Active ReplayGain mode.
    pub replay_gain_mode: ReplayGainMode,
    /// Suppress optional motion (rails snap, ambient/sphere freeze, lyrics jump).
    pub reduce_motion: bool,
    /// Choreography preset for synced lyrics rendering.
    pub lyrics_motion: LyricsMotionPreset,
    /// Automatically queue similar tracks when the queue runs low.
    pub autoplay_enabled: bool,
    /// Interface scale.
    pub ui_scale: UiScale,
    /// Consent to automatic problem reports; `None` until the user answered.
    pub auto_report: Option<bool>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            server_id: None,
            queue: Vec::new(),
            current_index: None,
            position_ms: 0,
            shuffle: false,
            original_order: Vec::new(),
            repeat: RepeatMode::Off,
            volume: 0.85,
            theme: ThemeMode::Mono,
            sidebar_open: true,
            right_drawer_open: false,
            right_tab: RightTab::Queue,
            output_device_id: None,
            replay_gain_mode: ReplayGainMode::Track,
            reduce_motion: false,
            lyrics_motion: LyricsMotionPreset::default(),
            autoplay_enabled: true,
            ui_scale: UiScale::default(),
            auto_report: None,
        }
    }
}
