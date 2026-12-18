//! Horizontal scrolling that keeps the caret inside a single-line input.

use super::TextInput;
use crate::scale::px;
use gpui::{Hsla, SharedString, TextRun, Window};

impl TextInput {
    pub(super) fn update_horizontal_scroll(&mut self, before: &str, after: &str, window: &Window) {
        let viewport_w = self.viewport_width.get();
        if self.state.value().is_empty() || viewport_w <= 16.0 {
            self.scroll_x = 0.0;
            return;
        }
        let caret_x = if before.is_empty() {
            0.0
        } else {
            crate::scale::design(shape_input_text(before, window).width)
        };
        let full = format!("{before}{after}");
        let total_w = crate::scale::design(shape_input_text(&full, window).width);
        let max_scroll = (total_w - viewport_w + 10.0).max(0.0);
        if caret_x - self.scroll_x > viewport_w - 8.0 {
            self.scroll_x = caret_x - viewport_w + 10.0;
        } else if caret_x < self.scroll_x {
            self.scroll_x = (caret_x - 8.0).max(0.0);
        }
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll);
    }
}

pub(super) fn shape_input_text(text: &str, window: &Window) -> gpui::ShapedLine {
    let font = window.text_style().font();
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_owned()), px(14.0), &[run], None)
}
