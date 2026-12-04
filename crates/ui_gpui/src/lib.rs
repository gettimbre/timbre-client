//! Tier-2 pure GPUI desktop shell and zero-rebuild Round 5 custom elements.

pub mod ambient_element;
mod chrome_views;
pub mod failures;
pub mod log_events;
pub mod lyrics_element;
pub mod lyrics_paint;
pub mod scrubber_element;
pub mod sphere_element;
pub mod spike;
pub mod spike_data;
pub mod theme;
pub mod views;

pub use ambient_element::{AMBIENT_FRAME_INTERVAL, AmbientGradientElement};
pub use lyrics_element::SpringLyricsElement;
pub use lyrics_paint::{ACTIVE_WORD_LIFT_PX, line_word_tokens};
pub use scrubber_element::ScrubberElement;
pub use sphere_element::MatrixSphereElement;
pub use spike::run_spike;
pub use spike_data::{PALETTE_PRESETS, PalettePreset, sample_enhanced_lyrics};
pub use theme::{ThemeTokens, lyric_word_color, tokens_for};
pub use views::{AmbientView, LyricsView, ScrubberView, SphereView};
