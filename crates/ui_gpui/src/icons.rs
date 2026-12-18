//! Embedded SVG icon asset source wired into GPUI's native
//! `SvgRenderer`.
//!
//! Every icon uses explicit `#ffffff` geometry on a `20x20` viewBox so GPUI's
//! alpha-mask rasterizer tints each glyph cleanly via `.text_color(...)` at 2x
//! HiDPI resolution without external crates or system font lookup.

use crate::scale::px;
use gpui::{AssetSource, Hsla, SharedString, Styled, Svg, svg};
use std::borrow::Cow;

const SVG_OPEN: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20">"#;
const SVG_CLOSE: &str = "</svg>";

/// Crisp monochrome vector icons rendered via `gpui::svg()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Icon {
    Search,
    Albums,
    Artists,
    Tracks,
    Folders,
    Playlists,
    Heart,
    HeartFill,
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Queue,
    Lyrics,
    Expand,
    Volume,
    VolumeMute,
    Cast,
    Close,
    Grid,
    Split,
    Grip,
    Refresh,
    Scan,
    Shield,
    Download,
    Alert,
    Sliders,
    Logout,
    Plus,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    Check,
    Minimize,
    Maximize,
    ArrowRight,
    Clock,
    Sources,
    Wave,
    Ban,
    BrandWave,
    BrandWaveEcho,
}

impl Icon {
    pub(crate) const fn path(self) -> &'static str {
        match self {
            Self::Search => "icons/search.svg",
            Self::Albums => "icons/albums.svg",
            Self::Artists => "icons/artists.svg",
            Self::Tracks => "icons/tracks.svg",
            Self::Folders => "icons/folders.svg",
            Self::Playlists => "icons/playlists.svg",
            Self::Heart => "icons/heart.svg",
            Self::HeartFill => "icons/heart-fill.svg",
            Self::Play => "icons/play.svg",
            Self::Pause => "icons/pause.svg",
            Self::Prev => "icons/prev.svg",
            Self::Next => "icons/next.svg",
            Self::Shuffle => "icons/shuffle.svg",
            Self::Repeat => "icons/repeat.svg",
            Self::RepeatOne => "icons/repeat-one.svg",
            Self::Queue => "icons/queue.svg",
            Self::Lyrics => "icons/lyrics.svg",
            Self::Expand => "icons/expand.svg",
            Self::Volume => "icons/vol.svg",
            Self::VolumeMute => "icons/vol-mute.svg",
            Self::Cast => "icons/cast.svg",
            Self::Close => "icons/close.svg",
            Self::Grid => "icons/grid.svg",
            Self::Split => "icons/split.svg",
            Self::Grip => "icons/grip.svg",
            Self::Refresh => "icons/refresh.svg",
            Self::Scan => "icons/scan.svg",
            Self::Shield => "icons/shield.svg",
            Self::Download => "icons/download.svg",
            Self::Alert => "icons/alert.svg",
            Self::Sliders => "icons/sliders.svg",
            Self::Logout => "icons/logout.svg",
            Self::Plus => "icons/plus.svg",
            Self::ChevronUp => "icons/chevron-up.svg",
            Self::ChevronDown => "icons/chevron-down.svg",
            Self::ChevronLeft => "icons/chevron-left.svg",
            Self::Check => "icons/check.svg",
            Self::Minimize => "icons/minimize.svg",
            Self::Maximize => "icons/maximize.svg",
            Self::ArrowRight => "icons/arrow-right.svg",
            Self::Clock => "icons/clock.svg",
            Self::Sources => "icons/sources.svg",
            Self::Wave => "icons/wave.svg",
            Self::Ban => "icons/ban.svg",
            Self::BrandWave => "icons/brand-wave.svg",
            Self::BrandWaveEcho => "icons/brand-wave-echo.svg",
        }
    }

    const fn body(self) -> &'static str {
        match self {
            Self::Search
            | Self::Albums
            | Self::Artists
            | Self::Tracks
            | Self::Folders
            | Self::Playlists
            | Self::Heart
            | Self::HeartFill
            | Self::Play
            | Self::Pause
            | Self::Prev
            | Self::Next
            | Self::Shuffle
            | Self::Repeat
            | Self::RepeatOne => self.media_body(),
            _ => self.chrome_body(),
        }
    }

    const fn media_body(self) -> &'static str {
        match self {
            Self::Search => {
                r##"<circle cx="9" cy="9" r="5.5" fill="none" stroke="#ffffff" stroke-width="1.5"/><path d="M13.2 13.2L17 17" stroke="#ffffff" stroke-width="1.5" stroke-linecap="square"/>"##
            }
            Self::Albums => {
                r##"<circle cx="10" cy="10" r="6.8" fill="none" stroke="#ffffff" stroke-width="1.45"/><circle cx="10" cy="10" r="2" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Artists => {
                r##"<circle cx="10" cy="6.8" r="3" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M4.2 16.5c.6-3 2.8-4.5 5.8-4.5s5.2 1.5 5.8 4.5" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Tracks => {
                r##"<path d="M8 14.5V5.5l8-1.5v9" fill="none" stroke="#ffffff" stroke-width="1.45" stroke-linejoin="miter"/><circle cx="6" cy="14.5" r="2" fill="none" stroke="#ffffff" stroke-width="1.45"/><circle cx="14" cy="13" r="2" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Folders => {
                r##"<path d="M3 5h5l1.6 1.8H17v9.2H3z" fill="none" stroke="#ffffff" stroke-width="1.45" stroke-linejoin="miter"/>"##
            }
            Self::Playlists => {
                r##"<path d="M3.5 5.5h8.5M3.5 10h8.5M3.5 14.5h5.5M14.5 14V5.8l3-0.7v7.3" fill="none" stroke="#ffffff" stroke-width="1.45" stroke-linejoin="miter"/><circle cx="13" cy="14" r="1.5" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Heart => {
                r##"<path d="M10 16.5s-6-3.9-6-8.4A3.5 3.5 0 0 1 10 5.6a3.5 3.5 0 0 1 6 2.5c0 4.5-6 8.4-6 8.4z" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::HeartFill => {
                r##"<path d="M10 16.8s-6.2-4-6.2-8.7A3.6 3.6 0 0 1 10 5.5a3.6 3.6 0 0 1 6.2 2.6c0 4.7-6.2 8.7-6.2 8.7z" fill="#ffffff"/>"##
            }
            Self::Play => r##"<path d="M6.4 4.3l10 5.7-10 5.7z" fill="#ffffff"/>"##,
            Self::Pause => {
                r##"<rect x="5.5" y="4.2" width="3" height="11.6" fill="#ffffff"/><rect x="11.5" y="4.2" width="3" height="11.6" fill="#ffffff"/>"##
            }
            Self::Prev => {
                r##"<path d="M15.2 5.2v9.6L7.6 10z" fill="#ffffff"/><rect x="4.8" y="5.2" width="1.8" height="9.6" fill="#ffffff"/>"##
            }
            Self::Next => {
                r##"<path d="M4.8 5.2v9.6L12.4 10z" fill="#ffffff"/><rect x="13.4" y="5.2" width="1.8" height="9.6" fill="#ffffff"/>"##
            }
            Self::Shuffle => {
                r##"<path d="M3 6h3l7 8h4M14.5 11.5L17 14l-2.5 2.5M14.5 3.5L17 6l-2.5 2.5M3 14h3l1.6-1.9M11.6 7.9L13 6h4" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Repeat => {
                r##"<path d="M14.5 3.5L17 6l-2.5 2.5M4 10V6h13M5.5 16.5L3 14l2.5-2.5M16 10v4H3" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            _ => {
                r##"<path d="M14.5 3.5L17 6l-2.5 2.5M4 9V6h13M5.5 16.5L3 14l2.5-2.5M16 11v3H3" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M9.3 8.8L10.3 7.8V12.4M9.1 12.4H11.3" fill="none" stroke="#ffffff" stroke-width="1.4"/>"##
            }
        }
    }

    const fn chrome_body(self) -> &'static str {
        match self {
            Self::Queue => {
                r##"<path d="M3.5 5.5h13M3.5 10h9M3.5 14.5h6M14 10.5l3.2 2-3.2 2z" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Lyrics => {
                r##"<path d="M4.2 4.5h11.6a1.4 1.4 0 0 1 1.4 1.4v7a1.4 1.4 0 0 1-1.4 1.4H8.6l-3.4 2.6v-2.6H4.2a1.4 1.4 0 0 1-1.4-1.4v-7a1.4 1.4 0 0 1 1.4-1.4z" fill="none" stroke="#ffffff" stroke-width="1.4" stroke-linejoin="round"/><path d="M6.4 8.2h7.2M6.4 11h4.6" fill="none" stroke="#ffffff" stroke-width="1.35" stroke-linecap="round"/>"##
            }
            Self::Expand => {
                r##"<path d="M12.5 4H16v3.5M16 4l-4.5 4.5M7.5 16H4v-3.5M4 16l4.5-4.5" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Volume => {
                r##"<path d="M3.5 8h3l4-3.3v10.6L6.5 12h-3z" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M13.5 7.5a3.5 3.5 0 0 1 0 5M15.7 5.5a6.2 6.2 0 0 1 0 9" fill="none" stroke="#ffffff" stroke-width="1.35"/>"##
            }
            Self::VolumeMute => {
                r##"<path d="M3.5 8h3l4-3.3v10.6L6.5 12h-3z" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M13.5 7.8l4 4.4M17.5 7.8l-4 4.4" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Cast => {
                r##"<rect x="3" y="14.7" width="1.6" height="1.6" fill="#ffffff"/><path d="M3 12a3.5 3.5 0 0 1 3.5 3.5M3 8.5a7 7 0 0 1 7 7" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M3 5.5V4h14v12h-4" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Close => {
                r##"<path d="M5.5 5.5l9 9M14.5 5.5l-9 9" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
            Self::Grid => {
                r##"<rect x="3.5" y="3.5" width="5.2" height="5.2" fill="none" stroke="#ffffff" stroke-width="1.4"/><rect x="11.3" y="3.5" width="5.2" height="5.2" fill="none" stroke="#ffffff" stroke-width="1.4"/><rect x="3.5" y="11.3" width="5.2" height="5.2" fill="none" stroke="#ffffff" stroke-width="1.4"/><rect x="11.3" y="11.3" width="5.2" height="5.2" fill="none" stroke="#ffffff" stroke-width="1.4"/>"##
            }
            Self::Split => {
                r##"<rect x="3" y="4" width="14" height="12" fill="none" stroke="#ffffff" stroke-width="1.4"/><path d="M9.5 4v12" stroke="#ffffff" stroke-width="1.4"/>"##
            }
            Self::Grip => {
                r##"<path d="M5 7.5h10M5 12.5h10" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Refresh => {
                r##"<path d="M16 10a6 6 0 1 1-1.6-4.1M16 4v3.4h-3.4" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Scan => {
                r##"<circle cx="10" cy="10" r="6.5" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M10 10l4.4-4.4" fill="none" stroke="#ffffff" stroke-width="1.45"/><circle cx="10" cy="10" r="1.4" fill="#ffffff"/>"##
            }
            Self::Shield => {
                r##"<path d="M10 3.2l5.5 2.2v4.3c0 3.4-2.3 5.9-5.5 7.1-3.2-1.2-5.5-3.7-5.5-7.1V5.4z" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Download => {
                r##"<path d="M10 3.5v9M6.5 9.5L10 13l3.5-3.5M4 15.5h12" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Alert => {
                r##"<rect x="3.5" y="3.5" width="13" height="13" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M10 6.5v4.2" stroke="#ffffff" stroke-width="1.65"/><rect x="9.2" y="12.4" width="1.6" height="1.6" fill="#ffffff"/>"##
            }
            Self::Sliders => {
                r##"<path d="M3.5 6h13M3.5 10h13M3.5 14h13" fill="none" stroke="#ffffff" stroke-width="1.35"/><rect x="6" y="4.5" width="2" height="3" fill="#ffffff"/><rect x="12" y="8.5" width="2" height="3" fill="#ffffff"/><rect x="7.5" y="12.5" width="2" height="3" fill="#ffffff"/>"##
            }
            Self::Logout => {
                r##"<path d="M8.5 4H4.5v12h4M11.5 6.5L15 10l-3.5 3.5M7 10h8" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::Plus => {
                r##"<path d="M10 4.5v11M4.5 10h11" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
            Self::ChevronUp => {
                r##"<path d="M5.5 12l4.5-4.5L14.5 12" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
            Self::ChevronDown => {
                r##"<path d="M5.5 8l4.5 4.5L14.5 8" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
            Self::ChevronLeft => {
                r##"<path d="M12 5.5L7.5 10 12 14.5" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
            Self::Minimize => {
                r##"<path d="M5 10h10" fill="none" stroke="#ffffff" stroke-width="1.45" stroke-linecap="round"/>"##
            }
            Self::Maximize => {
                r##"<rect x="5" y="5" width="10" height="10" rx="1.5" fill="none" stroke="#ffffff" stroke-width="1.4"/>"##
            }
            Self::ArrowRight => {
                r##"<path d="M4.5 10h10.5M11.5 6l4 4-4 4" fill="none" stroke="#ffffff" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"/>"##
            }
            Self::Clock => {
                r##"<circle cx="10" cy="10" r="6.4" fill="none" stroke="#ffffff" stroke-width="1.4"/><path d="M10 6.4V10l2.5 1.7" fill="none" stroke="#ffffff" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"##
            }
            Self::Sources => {
                r##"<circle cx="10" cy="10" r="6.5" fill="none" stroke="#ffffff" stroke-width="1.4"/><ellipse cx="10" cy="10" rx="3.1" ry="6.5" fill="none" stroke="#ffffff" stroke-width="1.25"/><path d="M3.8 10h12.4" fill="none" stroke="#ffffff" stroke-width="1.25"/>"##
            }
            Self::Wave => {
                r##"<path d="M2.8 10h2l1.6-4.2 2.4 8.6 2.4-11 2.4 9.4 1.6-2.8h2" fill="none" stroke="#ffffff" stroke-width="1.45" stroke-linejoin="round"/>"##
            }
            Self::Ban => {
                r##"<circle cx="10" cy="10" r="6.5" fill="none" stroke="#ffffff" stroke-width="1.45"/><path d="M5.4 14.6l9.2-9.2" fill="none" stroke="#ffffff" stroke-width="1.45"/>"##
            }
            Self::BrandWave => {
                r##"<path d="M2 10 C4.11 10 4.63 4 6.95 4 C9.26 4 10.74 16 13.05 16 C15.37 16 15.89 10 18 10" fill="none" stroke="#ffffff" stroke-width="1.79" stroke-linecap="round"/>"##
            }
            Self::BrandWaveEcho => {
                r##"<path d="M2 10 C4.11 10 5.16 7.16 7.26 7.16 C9.37 7.16 10.63 12.84 12.74 12.84 C14.84 12.84 15.89 10 18 10" fill="none" stroke="#ffffff" stroke-width="0.95" stroke-linecap="round"/>"##
            }
            _ => {
                r##"<path d="M4.5 10.5l3.5 3.5 7.5-8" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##
            }
        }
    }

    fn svg_bytes(self) -> Cow<'static, [u8]> {
        let mut s = String::with_capacity(SVG_OPEN.len() + self.body().len() + SVG_CLOSE.len());
        s.push_str(SVG_OPEN);
        s.push_str(self.body());
        s.push_str(SVG_CLOSE);
        Cow::Owned(s.into_bytes())
    }

    const ALL: [Self; 46] = [
        Self::Search,
        Self::Albums,
        Self::Artists,
        Self::Tracks,
        Self::Folders,
        Self::Playlists,
        Self::Heart,
        Self::HeartFill,
        Self::Play,
        Self::Pause,
        Self::Prev,
        Self::Next,
        Self::Shuffle,
        Self::Repeat,
        Self::RepeatOne,
        Self::Queue,
        Self::Lyrics,
        Self::Expand,
        Self::Volume,
        Self::VolumeMute,
        Self::Cast,
        Self::Close,
        Self::Grid,
        Self::Split,
        Self::Grip,
        Self::Refresh,
        Self::Scan,
        Self::Shield,
        Self::Download,
        Self::Alert,
        Self::Sliders,
        Self::Logout,
        Self::Plus,
        Self::ChevronUp,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::Check,
        Self::Minimize,
        Self::Maximize,
        Self::ArrowRight,
        Self::Clock,
        Self::Sources,
        Self::Wave,
        Self::Ban,
        Self::BrandWave,
        Self::BrandWaveEcho,
    ];
}

/// Embedded GPUI [`AssetSource`] serving Timbre's monochrome vector icons.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmbeddedIcons;

impl AssetSource for EmbeddedIcons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| icon.svg_bytes()))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        if path.is_empty() || path == "icons" || path == "icons/" {
            Ok(Icon::ALL
                .iter()
                .map(|icon| SharedString::from(icon.path()))
                .collect())
        } else {
            Ok(Vec::new())
        }
    }
}

/// Render an embedded monochrome SVG icon tinted by `color`.
pub(crate) fn icon(which: Icon, size_px: f32, color: Hsla) -> Svg {
    svg()
        .path(which.path())
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_embedded_icons_load_as_valid_explicit_white_svgs() {
        let source = EmbeddedIcons;
        let listed = source.list("icons").expect("list icons");
        assert_eq!(listed.len(), Icon::ALL.len());

        for ic in Icon::ALL {
            let bytes = source
                .load(ic.path())
                .expect("load result")
                .expect("icon bytes present");
            let text = std::str::from_utf8(&bytes).expect("utf8 svg");
            assert!(text.contains(r#"viewBox="0 0 20 20""#), "{}", ic.path());
            assert!(text.contains("#ffffff"), "{}", ic.path());
            assert!(!text.contains("currentColor"), "{}", ic.path());
        }
    }
}
