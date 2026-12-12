//! Panic-free single-line ellipsis element replacing GPUI 0.2.2's
//! `TextLayout::truncate_line` + repeated-layout-pass `runs` mutation bug.

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, ShapedLine, SharedString, Stateful, Style,
    TextAlign, TextStyle, Window, point, prelude::*, px, size,
};
use std::borrow::Cow;
use std::panic::Location;

/// Adds a child line of text that is cut with an ellipsis when it does not fit.
pub(crate) trait EllipsisExt: ParentElement + Styled + Sized {
    fn child_ellipsis(self, text: impl Into<SharedString>) -> Self {
        self.min_w(px(0.0))
            .overflow_hidden()
            .child(EllipsisText::new(text))
    }
}

impl EllipsisExt for Div {}
impl EllipsisExt for Stateful<Div> {}

/// Single-line text element that measures naturally and truncates safely on
/// UTF-8 character boundaries with a trailing ellipsis (`\u{2026}`).
pub(crate) struct EllipsisText {
    text: SharedString,
}

impl EllipsisText {
    pub(crate) fn new(text: impl Into<SharedString>) -> Self {
        let raw: SharedString = text.into();
        let clean = match sanitize_single_line(&raw) {
            Cow::Borrowed(_) => raw,
            Cow::Owned(cleaned) => SharedString::from(cleaned),
        };
        Self { text: clean }
    }
}

pub(crate) struct EllipsisLayoutState {
    clean: SharedString,
    text_style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
    natural: Option<ShapedLine>,
}

impl IntoElement for EllipsisText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for EllipsisText {
    type RequestLayoutState = EllipsisLayoutState;
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text_style = window.text_style();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = text_style
            .line_height
            .to_pixels(font_size.into(), window.rem_size());

        let natural = (!self.text.is_empty()).then(|| {
            let run = text_style.to_run(self.text.len());
            window
                .text_system()
                .shape_line(self.text.clone(), font_size, &[run], None)
        });
        let natural_w = natural.as_ref().map_or(px(0.0), |line| line.width.ceil());

        let style = Style {
            flex_shrink: 1.0,
            min_size: size(px(0.0).into(), gpui::Length::Auto),
            ..Style::default()
        };
        let layout_id = window.request_measured_layout(style, move |known, avail, _, _| {
            size(
                measured_width(known.width, avail.width, natural_w),
                line_height,
            )
        });

        let state = EllipsisLayoutState {
            clean: self.text.clone(),
            text_style,
            font_size,
            line_height,
            natural,
        };
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let natural = state.natural.as_ref()?;
        if bounds.size.width <= px(0.5) {
            return None;
        }
        if natural.width <= bounds.size.width + px(0.5) {
            return Some(natural.clone());
        }
        let truncated = {
            let mut wrapper = window
                .text_system()
                .line_wrapper(state.text_style.font(), state.font_size);
            let mut dummy_runs = Vec::new();
            wrapper.truncate_line(
                state.clean.clone(),
                bounds.size.width,
                "\u{2026}",
                &mut dummy_runs,
            )
        };
        if truncated.is_empty() {
            return None;
        }
        let run = state.text_style.to_run(truncated.len());
        Some(
            window
                .text_system()
                .shape_line(truncated, state.font_size, &[run], None),
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(shaped) = prepaint.as_ref() else {
            return;
        };
        let line_width = shaped.width;
        let offset_x = match state.text_style.text_align {
            TextAlign::Left => px(0.0),
            TextAlign::Center => ((bounds.size.width - line_width) * 0.5).max(px(0.0)),
            TextAlign::Right => (bounds.size.width - line_width).max(px(0.0)),
        };
        let origin = point(bounds.origin.x + offset_x, bounds.origin.y);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let _ = shaped.paint(origin, state.line_height, window, cx);
        });
    }
}

/// Width the line asks for. Min-content is the full line, as for CSS
/// `white-space: nowrap`: taffy 0.9 keeps a min-content measurement as the
/// final size of a flex row with `align-items` inside a flex column, so an
/// ellipsis-wide answer there painted bare ellipses. `min_w(0)` on the
/// wrappers still lets the line shrink.
pub(crate) fn measured_width(
    known: Option<Pixels>,
    avail: AvailableSpace,
    natural: Pixels,
) -> Pixels {
    match (known, avail) {
        (Some(k), _) => k.max(px(0.0)),
        (None, AvailableSpace::Definite(a)) => natural.min(a.max(px(0.0))),
        (None, AvailableSpace::MaxContent | AvailableSpace::MinContent) => natural,
    }
}

/// Replace `\r\n`, `\r`, and `\n` with spaces without allocating when clean.
pub(crate) fn sanitize_single_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\n', '\r']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            out.push(' ');
        } else if ch == '\n' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_content_keeps_the_whole_line() {
        let natural = px(127.0);
        assert_eq!(
            measured_width(None, AvailableSpace::MinContent, natural),
            natural
        );
        assert_eq!(
            measured_width(None, AvailableSpace::MaxContent, natural),
            natural
        );
        assert_eq!(
            measured_width(None, AvailableSpace::Definite(px(90.0)), natural),
            px(90.0)
        );
        assert_eq!(
            measured_width(None, AvailableSpace::Definite(px(400.0)), natural),
            natural
        );
        assert_eq!(
            measured_width(Some(px(40.0)), AvailableSpace::MinContent, natural),
            px(40.0)
        );
    }

    #[test]
    fn sanitize_single_line_avoids_allocation_on_clean_utf8_and_flattens_newlines() {
        let cyrillic = "ЛУЧШАЯ русская арт-инди-альт-рок ГРУППА // конец солнечных дней / ксд";
        let clean = sanitize_single_line(cyrillic);
        assert!(matches!(clean, Cow::Borrowed(_)));
        assert_eq!(clean.as_ref(), cyrillic);

        assert_eq!(sanitize_single_line("").as_ref(), "");
        assert_eq!(sanitize_single_line("line1\nline2").as_ref(), "line1 line2");
        assert_eq!(
            sanitize_single_line("line1\r\nline2\rline3").as_ref(),
            "line1 line2 line3"
        );
        assert_eq!(
            EllipsisText::new("Café ☕\r\nNoir").text.as_ref(),
            "Café ☕ Noir"
        );
    }
}
