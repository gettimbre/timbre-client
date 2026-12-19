//! Tier-2 pure GPUI desktop shell and custom animated elements.

pub mod ambient_cadence;
pub mod ambient_element;
pub mod app;
mod brand_mark;
#[cfg(feature = "spike")]
mod chrome_views;
pub mod failures;
pub mod frame_clock;
pub mod host;
pub mod icons;
pub mod log_events;
#[cfg(all(test, feature = "spike"))]
mod lyrics_container_test;
mod lyrics_effects;
pub mod lyrics_element;
#[cfg(all(test, feature = "spike"))]
mod lyrics_fixtures;
pub mod lyrics_font;
#[cfg(all(test, feature = "spike", windows))]
mod lyrics_hwnd_test;
mod lyrics_input;
mod lyrics_interlude;
#[cfg(all(test, feature = "spike"))]
mod lyrics_offset_test;
pub mod lyrics_paint;
pub mod lyrics_preview;
mod lyrics_shape;
mod lyrics_state;
mod lyrics_sweep;
#[cfg(all(test, feature = "spike"))]
mod lyrics_sync_test;
#[cfg(test)]
mod player_recovery_test;
#[cfg(test)]
mod provider_playlist_test;
#[cfg(all(test, feature = "spike"))]
mod rail_isolation_test;
pub mod scale;
pub mod scroll_thumb;
pub mod scrubber_element;
mod shell_backdrop;
pub mod smooth_scroll;
#[cfg(test)]
mod sources_flow_test;
#[cfg(test)]
mod sources_test_fixtures;
#[cfg(test)]
mod sources_test_host;
pub mod sphere_element;
#[cfg(feature = "spike")]
pub mod spike;
#[cfg(feature = "spike")]
pub mod spike_data;
#[cfg(all(test, feature = "spike"))]
mod spike_runtime_test;
#[cfg(test)]
mod stale_view_test;
#[cfg(all(test, feature = "spike"))]
mod test_host;
pub mod theme;
mod theme_color;
#[cfg(test)]
mod unified_catalog_test;
#[cfg(test)]
mod unified_reload_test;
pub mod views;

pub use ambient_cadence::{AMBIENT_DRIFT_INTERVAL, AMBIENT_TRANSITION_INTERVAL};
pub use ambient_element::AmbientGradientElement;
pub use app::TimbreApp;
pub use host::AppHost;
pub use icons::EmbeddedIcons;
pub use lyrics_element::SpringLyricsElement;
pub use lyrics_font::{LYRICS_FONT_FAMILY, ensure_lyrics_fonts};
pub use lyrics_paint::{ACTIVE_WORD_LIFT_PX, line_word_tokens};
pub use scrubber_element::{ScrubberElement, SeekCallback};
pub use sphere_element::MatrixSphereElement;
#[cfg(feature = "spike")]
pub use spike_data::{PALETTE_PRESETS, PalettePreset, sample_enhanced_lyrics};
pub use theme::{
    ThemeTokens, lyric_dot_color, lyric_word_color, lyric_word_color_styled, lyric_word_glow_color,
    tokens_for, tokens_for_with_palette,
};
pub use views::{AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView};

use crate::failures::WINDOW_OPEN_FAILED;
#[cfg(feature = "spike")]
use crate::log_events::SPIKE_WINDOW_OPENED;
use crate::log_events::{APP_WINDOW_OPENED, WINDOW_OPEN_FAILED as LOG_WINDOW_OPEN_FAILED};
#[cfg(feature = "spike")]
use crate::spike::SpikeView;
#[cfg(feature = "spike")]
use crate::spike_data::StderrLogger;
use gpui::{
    App, Bounds, SharedString, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use std::sync::Arc;
#[cfg(feature = "spike")]
use timbre_client_kernel::Logger;
use timbre_client_kernel::{ClientFailure, Level, RecoveryKind, Value};

/// Screenshot and automation runs set this to open the window hidden and
/// unfocused; the harness then shows it off-screen with `SWP_NOACTIVATE`.
/// gpui shows windows through `SetWindowPlacement`, which pulls off-screen
/// bounds back onto a monitor, so bounds alone cannot keep it out of sight.
pub const TEST_WINDOW_ENV: &str = "TIMBRE_TEST_WINDOW";

fn test_window_requested() -> bool {
    std::env::var_os(TEST_WINDOW_ENV).is_some_and(|value| !value.is_empty())
}

/// Launch the Timbre desktop GPUI application wired to `host`.
pub fn run_app(host: Arc<dyn AppHost>) {
    let logger = host.logger();
    let test_window = test_window_requested();
    gpui_platform::application()
        .with_assets(EmbeddedIcons)
        .run(move |cx: &mut App| {
            ensure_lyrics_fonts(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1360.0), px(840.0)), cx);
            let window_host = Arc::clone(&host);
            let quit_host = Arc::clone(&host);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(
                        px(scale::MIN_LAYOUT_WIDTH),
                        px(scale::MIN_LAYOUT_HEIGHT),
                    )),
                    window_background: shell_backdrop::default_window_background(cfg!(
                        target_os = "windows"
                    )),
                    titlebar: Some(TitlebarOptions {
                        title: Some(SharedString::new_static("Timbre")),
                        appears_transparent: true,
                        ..TitlebarOptions::default()
                    }),
                    app_id: Some("app.timbre.desktop".to_owned()),
                    show: !test_window,
                    focus: !test_window,
                    // GPUI 0.3 defaults throttle unfocused, low-power, and thermal
                    // frames to 30/60 FPS; Wayland already parks idle windows at 0 FPS.
                    inactive_frame_interval: None,
                    low_power_frame_interval: None,
                    thermal_frame_interval: None,
                    ..WindowOptions::default()
                },
                |window, cx| {
                    window.set_window_title("Timbre");
                    let app_entity = cx.new(|cx| TimbreApp::new(window_host, window, cx));
                    let weak_close = app_entity.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        let _ = weak_close.update(cx, |app, _| app.persist_ui_prefs_sync());
                        true
                    });
                    let weak_quit = app_entity.downgrade();
                    cx.on_app_quit(move |cx| {
                        let _ = weak_quit.update(cx, |app, _| app.persist_ui_prefs_sync());
                        let host = Arc::clone(&quit_host);
                        async move {
                            host.shutdown();
                        }
                    })
                    .detach();
                    app_entity
                },
            );
            let open_logger = Arc::clone(&logger);
            cx.spawn(async move |cx| match opened.await {
                Ok(_) => {
                    open_logger.emit(
                        Level::Info,
                        APP_WINDOW_OPENED,
                        &[("width", Value::Int(1360)), ("height", Value::Int(840))],
                    );
                    if !test_window {
                        cx.update(|cx| cx.activate(true));
                    }
                }
                Err(err) => {
                    let failure = ClientFailure::new(
                        WINDOW_OPEN_FAILED,
                        RecoveryKind::Internal,
                        "Failed to open desktop window.",
                    )
                    .with_detail(err.to_string());
                    open_logger.emit(
                        Level::Error,
                        LOG_WINDOW_OPEN_FAILED,
                        &[
                            ("code", Value::Str(failure.code.as_str())),
                            (
                                "detail",
                                Value::Str(failure.detail.as_deref().unwrap_or("")),
                            ),
                        ],
                    );
                }
            })
            .detach();
        });
}

/// Launch the interactive GPUI desktop rendering spike.
#[cfg(feature = "spike")]
pub fn run_spike() {
    let logger: Arc<dyn Logger> = Arc::new(StderrLogger);
    gpui_platform::application()
        .with_assets(EmbeddedIcons)
        .run(move |cx: &mut App| {
            ensure_lyrics_fonts(cx);
            cx.on_window_closed(|cx, _| {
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
            let open_logger = Arc::clone(&logger);
            cx.spawn(async move |cx| match opened.await {
                Ok(_) => {
                    open_logger.emit(
                        Level::Info,
                        SPIKE_WINDOW_OPENED,
                        &[("width", Value::Int(1120)), ("height", Value::Int(740))],
                    );
                    cx.update(|cx| cx.activate(true));
                }
                Err(err) => {
                    let failure = ClientFailure::new(
                        WINDOW_OPEN_FAILED,
                        RecoveryKind::Internal,
                        "Failed to open desktop window.",
                    )
                    .with_detail(err.to_string());
                    open_logger.emit(
                        Level::Error,
                        LOG_WINDOW_OPEN_FAILED,
                        &[
                            ("code", Value::Str(failure.code.as_str())),
                            (
                                "detail",
                                Value::Str(failure.detail.as_deref().unwrap_or("")),
                            ),
                        ],
                    );
                }
            })
            .detach();
        });
}
