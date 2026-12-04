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
#[cfg(test)]
mod spike_runtime_test;
pub mod theme;
pub mod views;

pub use ambient_element::{AMBIENT_FRAME_INTERVAL, AmbientGradientElement};
pub use lyrics_element::SpringLyricsElement;
pub use lyrics_paint::{ACTIVE_WORD_LIFT_PX, line_word_tokens};
pub use scrubber_element::ScrubberElement;
pub use sphere_element::MatrixSphereElement;
pub use spike_data::{PALETTE_PRESETS, PalettePreset, sample_enhanced_lyrics};
pub use theme::{ThemeTokens, lyric_word_color, tokens_for};
pub use views::{AmbientView, LyricsView, ScrubberView, SphereView};

use crate::failures::WINDOW_OPEN_FAILED;
use crate::log_events::SPIKE_WINDOW_OPENED;
use crate::spike::SpikeView;
use crate::spike_data::StderrLogger;
use gpui::{
    App, Application, Bounds, SharedString, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use std::sync::Arc;
use timbre_client_kernel::{ClientFailure, Level, Logger, RecoveryKind, Value};

/// Launch the interactive Round 5 GPUI desktop rendering spike.
pub fn run_spike() {
    let logger: Arc<dyn Logger> = Arc::new(StderrLogger);
    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1120.0), px(740.0)), cx);
        let view_logger = Arc::clone(&logger);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::new_static("Timbre")),
                    ..TitlebarOptions::default()
                }),
                ..WindowOptions::default()
            },
            |window, cx| {
                window.set_window_title("Timbre");
                cx.new(|cx| SpikeView::new(view_logger, window, cx))
            },
        );
        match opened {
            Ok(_) => {
                logger.emit(
                    Level::Info,
                    SPIKE_WINDOW_OPENED,
                    &[("width", Value::Int(1120)), ("height", Value::Int(740))],
                );
                cx.activate(true);
            }
            Err(err) => {
                let failure = ClientFailure::new(
                    WINDOW_OPEN_FAILED,
                    RecoveryKind::Internal,
                    "Failed to open desktop window.",
                )
                .with_detail(err.to_string());
                logger.emit(
                    Level::Error,
                    SPIKE_WINDOW_OPENED,
                    &[
                        ("code", Value::Str(failure.code.as_str())),
                        (
                            "detail",
                            Value::Str(failure.detail.as_deref().unwrap_or("")),
                        ),
                    ],
                );
            }
        }
    });
}
