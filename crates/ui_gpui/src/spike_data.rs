//! Sample album smoked palettes, Enhanced LRC fixture, and simulated DAC clock.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use timbre_client_kernel::{
    Level, LogEvent, Logger, LyricsLine, LyricsTrack, PlaybackClock, PlaybackState, Rgb,
    SmokedPalette, Value, WordCue,
};

/// Duration of the sample spike track in milliseconds.
pub const SAMPLE_DURATION_MS: u64 = 36_800;
/// Sample rate of the simulated DAC clock in Hz.
pub const SAMPLE_RATE_HZ: u32 = 48_000;

/// Sample smoked album palette shown in `Song` theme mode.
#[derive(Clone, Copy, Debug)]
pub struct PalettePreset {
    /// Display name shown on the switcher chip.
    pub name: &'static str,
    /// Three-stop atmospheric palette.
    pub palette: SmokedPalette,
}

/// Built-in Round 5 `Song` theme presets.
pub const PALETTE_PRESETS: [PalettePreset; 3] = [
    PalettePreset {
        name: "Eternal Blue",
        palette: SmokedPalette::new(
            Rgb::new(32, 68, 86),
            Rgb::new(18, 42, 56),
            Rgb::new(78, 128, 148),
        ),
    },
    PalettePreset {
        name: "Trinket",
        palette: SmokedPalette::new(
            Rgb::new(112, 48, 28),
            Rgb::new(32, 46, 82),
            Rgb::new(148, 82, 48),
        ),
    },
    PalettePreset {
        name: "Nocturne",
        palette: SmokedPalette::new(
            Rgb::new(38, 52, 74),
            Rgb::new(24, 30, 44),
            Rgb::new(84, 102, 128),
        ),
    },
];

type RawLine = (u64, &'static str, &'static [(u64, &'static str)]);

const SAMPLE_LINES: &[RawLine] = &[
    (
        0,
        "Do not know why I am hoping for",
        &[
            (0, "Do not"),
            (650, "know"),
            (1_200, "why"),
            (1_750, "I am"),
            (2_450, "hoping"),
            (3_200, "for"),
        ],
    ),
    (
        3_800,
        "What I will not receive",
        &[
            (3_800, "What"),
            (4_400, "I"),
            (4_950, "will not"),
            (5_900, "receive"),
        ],
    ),
    (
        7_400,
        "Falling for the promise of the",
        &[
            (7_400, "Falling"),
            (8_250, "for"),
            (8_750, "the"),
            (9_200, "promise"),
            (10_200, "of"),
            (10_750, "the"),
        ],
    ),
    (
        11_400,
        "Eternal blue machine",
        &[(11_400, "Eternal"), (12_700, "blue"), (13_650, "machine")],
    ),
    (
        15_200,
        "Going around like a revolver",
        &[
            (15_200, "Going"),
            (16_000, "around"),
            (17_000, "like"),
            (17_650, "a"),
            (18_100, "revolver"),
        ],
    ),
    (
        19_400,
        "It has been decided how we lose",
        &[
            (19_400, "It has"),
            (20_100, "been"),
            (20_700, "decided"),
            (21_800, "how"),
            (22_350, "we"),
            (22_800, "lose"),
        ],
    ),
    (
        23_400,
        "There is a static under silver water",
        &[
            (23_400, "There is"),
            (24_150, "a"),
            (24_500, "static"),
            (25_400, "under"),
            (26_150, "silver"),
            (27_000, "water"),
        ],
    ),
    (
        27_800,
        "I keep on listening through the noise",
        &[
            (27_800, "I keep"),
            (28_650, "on"),
            (29_100, "listening"),
            (30_250, "through"),
            (31_000, "the"),
            (31_500, "noise"),
        ],
    ),
    (
        32_300,
        "Already pulling me under again",
        &[
            (32_300, "Already"),
            (33_300, "pulling"),
            (34_200, "me"),
            (34_850, "under"),
            (35_750, "again"),
        ],
    ),
];

/// Sample Enhanced LRC track including leading untagged text and inline word cues.
pub fn sample_enhanced_lyrics() -> LyricsTrack {
    LyricsTrack {
        language: Some("en".to_owned()),
        description: Some("Round 5 GPUI Spike".to_owned()),
        synced: true,
        lines: SAMPLE_LINES
            .iter()
            .map(|&(start_ms, text, raw_words)| LyricsLine {
                start_ms: Some(start_ms),
                text: text.to_owned(),
                words: raw_words
                    .iter()
                    .map(|&(w_start, w_text)| WordCue {
                        start_ms: w_start,
                        text: w_text.to_owned(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Structured stderr logger used by the desktop rendering spike.
pub(crate) struct StderrLogger;

impl Logger for StderrLogger {
    fn enabled(&self, _level: Level, _event: LogEvent) -> bool {
        true
    }

    fn emit(&self, level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]) {
        let mut sink = std::io::stderr().lock();
        let _ = write!(sink, "level={} event={}", level.as_str(), event.as_str());
        for (key, value) in fields {
            match value {
                Value::Bool(v) => {
                    let _ = write!(sink, " {key}={v}");
                }
                Value::Int(v) => {
                    let _ = write!(sink, " {key}={v}");
                }
                Value::Float(v) => {
                    let _ = write!(sink, " {key}={v:.3}");
                }
                Value::Str(v) => {
                    let _ = write!(sink, " {key}={v:?}");
                }
                Value::Redacted => {
                    let _ = write!(sink, " {key}=\"***\"");
                }
            }
        }
        let _ = writeln!(sink);
    }
}

/// Spawn a lightweight background ticker simulating an audio DAC thread driving
/// `PlaybackClock::advance_samples` at ~120 Hz.
pub(crate) fn spawn_simulated_dac_clock(clock: Arc<PlaybackClock>, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("timbre-spike-clock".to_owned())
        .spawn(move || {
            let mut last = Instant::now();
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(8));
                let now = Instant::now();
                let dt_micros = now.saturating_duration_since(last).as_micros();
                last = now;
                let snap = clock.snapshot();
                if snap.state != PlaybackState::Playing {
                    continue;
                }
                let samples = (dt_micros * u128::from(snap.sample_rate)) / 1_000_000;
                let delta = u64::try_from(samples).unwrap_or(0);
                clock.advance_samples(delta);
                if snap.duration_ms > 0 && clock.position_ms() >= snap.duration_ms {
                    clock.seek_ms(0);
                }
            }
        });
}
