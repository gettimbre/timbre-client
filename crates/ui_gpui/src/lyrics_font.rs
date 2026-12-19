//! Bundled editorial serif typeface (`Spectral`, SIL OFL 1.1) for lyrics.
//!
//! Loading static TTF faces directly into GPUI's `TextSystem` ensures
//! identical Latin and Cyrillic rendering across Linux, Windows, and macOS
//! while delegating CJK glyphs cleanly to serif-first system fallback fonts.

use gpui::{App, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Global, SharedString};
use std::borrow::Cow;

/// Primary bundled typeface family used by `SpringLyricsElement`.
pub const LYRICS_FONT_FAMILY: &str = "Spectral";

const SPECTRAL_REGULAR: &[u8] = include_bytes!("../assets/fonts/Spectral-Regular.ttf");
const SPECTRAL_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Spectral-Medium.ttf");
const SPECTRAL_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Spectral-SemiBold.ttf");

/// Serif-first CJK fallback stack so Japanese, Chinese, and Korean lines
/// harmonize with Spectral when matching system faces are installed.
const CJK_FALLBACK_FAMILIES: &[&str] = &[
    "Noto Serif CJK JP",
    "Hiragino Mincho ProN",
    "Yu Mincho",
    "Noto Serif CJK SC",
    "Noto Serif CJK TC",
    "Noto Serif CJK KR",
    "Noto Sans CJK JP",
    "Yu Gothic",
    "Meiryo",
    "PingFang SC",
    "Microsoft YaHei",
];

struct LyricsFontsLoaded;

impl Global for LyricsFontsLoaded {}

/// Register the bundled `Spectral` static faces once per GPUI `App` instance.
///
/// Returns `true` when the fonts are available in the app's `TextSystem`.
/// Calling this more than once on the same `App` is a cheap O(1) no-op so
/// `fontdb` caches are never invalidated after startup.
pub fn ensure_lyrics_fonts(cx: &mut App) -> bool {
    if cx.has_global::<LyricsFontsLoaded>() {
        return true;
    }
    let fonts = vec![
        Cow::Borrowed(SPECTRAL_REGULAR),
        Cow::Borrowed(SPECTRAL_MEDIUM),
        Cow::Borrowed(SPECTRAL_SEMIBOLD),
    ];
    if cx.text_system().add_fonts(fonts).is_ok() {
        cx.set_global(LyricsFontsLoaded);
        true
    } else {
        false
    }
}

/// Build a GPUI [`Font`] targeting bundled `Spectral` at `weight` with
/// serif-first CJK system fallbacks.
pub(crate) fn lyrics_font(weight: FontWeight) -> Font {
    let fallbacks = CJK_FALLBACK_FAMILIES
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<Vec<_>>();
    Font {
        family: SharedString::new_static(LYRICS_FONT_FAMILY),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
        weight,
        style: FontStyle::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::px;
    use gpui::{Empty, Hsla, TestAppContext, TextRun};

    #[test]
    fn bundled_spectral_assets_are_valid_sfnt_ttf_files() {
        for bytes in [SPECTRAL_REGULAR, SPECTRAL_MEDIUM, SPECTRAL_SEMIBOLD] {
            assert!(bytes.len() > 200_000, "unexpectedly small font asset");
            assert_eq!(
                bytes.get(..4),
                Some(&[0x00, 0x01, 0x00, 0x00][..]),
                "expected TrueType sfnt header"
            );
        }
    }

    #[test]
    fn lyrics_font_descriptor_sets_family_weights_and_cjk_fallbacks() {
        for weight in [FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::SEMIBOLD] {
            let font = lyrics_font(weight);
            assert_eq!(font.family.as_ref(), LYRICS_FONT_FAMILY);
            assert_eq!(font.weight, weight);
            assert_eq!(font.style, FontStyle::Normal);
            let fallbacks = font
                .fallbacks
                .as_ref()
                .map_or(&[][..], FontFallbacks::fallback_list);
            assert!(fallbacks.iter().any(|f| f == "Noto Serif CJK JP"));
            assert!(fallbacks.iter().any(|f| f == "Hiragino Mincho ProN"));
            assert!(fallbacks.iter().any(|f| f == "Noto Sans CJK JP"));
        }
    }

    #[gpui::test]
    fn ensure_lyrics_fonts_registers_idempotently_and_shapes_multilingual_text(
        cx: &mut TestAppContext,
    ) {
        let loaded = cx.update(ensure_lyrics_fonts);
        assert!(loaded, "bundled Spectral fonts must register cleanly");
        assert!(cx.update(ensure_lyrics_fonts), "second call is idempotent");

        let (_view, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, _| {
            for sample in [
                "Hold onto the quiet glow",
                "Свет в тишине вечной ночи",
                "夜の光がそっと揺れている",
                "Echo — Свет — 夜の光",
            ] {
                let run = TextRun {
                    len: sample.len(),
                    font: lyrics_font(FontWeight::SEMIBOLD),
                    color: Hsla::white(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(sample),
                    px(28.0),
                    &[run],
                    None,
                );
                assert!(
                    f32::from(shaped.width) > 0.0,
                    "sample {sample:?} produced zero width"
                );
            }
        });
    }
}
