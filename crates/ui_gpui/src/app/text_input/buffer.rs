//! Pure headless-testable text buffer and cursor state (`TextInputState`).

/// Outcome returned by [`TextInputState::handle_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputAction {
    /// No text change and no submit/escape event.
    None,
    /// Input text content changed.
    Changed,
    /// User pressed `Enter` to submit the field.
    Submit,
    /// User pressed `Escape` to leave or clear focus.
    Escape,
}

/// Pure headless-testable text buffer and cursor state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInputState {
    value: String,
    /// Character index (`0..=chars().count()`).
    cursor: usize,
    select_all: bool,
    masked: bool,
    placeholder: String,
}

impl TextInputState {
    /// Construct an empty text input state.
    pub fn new(placeholder: impl Into<String>, masked: bool) -> Self {
        Self {
            value: String::new(),
            cursor: 0,
            select_all: false,
            masked,
            placeholder: placeholder.into(),
        }
    }

    /// Construct a text input pre-populated with `initial`.
    pub fn with_value(
        placeholder: impl Into<String>,
        initial: impl Into<String>,
        masked: bool,
    ) -> Self {
        let value = initial.into();
        let cursor = value.chars().count();
        Self {
            value,
            cursor,
            select_all: false,
            masked,
            placeholder: placeholder.into(),
        }
    }

    /// Borrow the raw unmasked value.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Current character cursor offset.
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Whether the entire text is currently selected (`Ctrl+A`).
    pub const fn is_all_selected(&self) -> bool {
        self.select_all
    }

    /// Whether input renders bullets (`\u{2022}`) instead of plaintext.
    pub const fn is_masked(&self) -> bool {
        self.masked
    }

    /// Placeholder text shown when empty.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Replace the value and place cursor at the end.
    pub fn set_value(&mut self, next: impl Into<String>) {
        self.value = next.into();
        self.cursor = self.value.chars().count();
        self.select_all = false;
    }

    /// Clear all text and reset cursor to `0`.
    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
        self.select_all = false;
    }

    /// Update masked display mode (for switching between API key / Bearer / plaintext).
    pub fn set_masked(&mut self, masked: bool) {
        self.masked = masked;
    }

    /// Update placeholder label.
    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.placeholder = placeholder.into();
    }

    /// Render display string split cleanly into `(before_cursor, after_cursor)` segments.
    pub fn display_segments(&self) -> (String, String) {
        if self.masked {
            let total = self.value.chars().count();
            let split = self.cursor.min(total);
            let before = "\u{2022}".repeat(split);
            let after = "\u{2022}".repeat(total.saturating_sub(split));
            (before, after)
        } else {
            let byte_idx = self.cursor_byte_index();
            let before = self.value.get(..byte_idx).unwrap_or("").to_owned();
            let after = self.value.get(byte_idx..).unwrap_or("").to_owned();
            (before, after)
        }
    }

    /// Insert text at cursor (stripping CR/LF), replacing the full buffer if `select_all`.
    pub fn insert_str(&mut self, text: &str) -> bool {
        let cleaned: String = text
            .chars()
            .filter(|&ch| ch != '\r' && ch != '\n' && !ch.is_control())
            .collect();
        if cleaned.is_empty() {
            return false;
        }
        if self.select_all {
            self.value.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        let byte_idx = self.cursor_byte_index();
        self.value.insert_str(byte_idx, &cleaned);
        self.cursor = self.cursor.saturating_add(cleaned.chars().count());
        true
    }

    /// Delete one character before the cursor (or clear all when `select_all`).
    pub fn backspace(&mut self) -> bool {
        if self.select_all {
            let had = !self.value.is_empty();
            self.clear();
            return had;
        }
        if self.cursor == 0 {
            return false;
        }
        let end = self.cursor_byte_index();
        self.cursor -= 1;
        let start = self.cursor_byte_index();
        self.value.replace_range(start..end, "");
        true
    }

    /// Delete one character after the cursor (or clear all when `select_all`).
    pub fn delete(&mut self) -> bool {
        if self.select_all {
            let had = !self.value.is_empty();
            self.clear();
            return had;
        }
        let count = self.value.chars().count();
        if self.cursor >= count {
            return false;
        }
        let start = self.cursor_byte_index();
        let next_byte = self
            .value
            .char_indices()
            .nth(self.cursor + 1)
            .map_or(self.value.len(), |(idx, _)| idx);
        self.value.replace_range(start..next_byte, "");
        true
    }

    /// Move cursor left by one character.
    pub fn move_left(&mut self) {
        self.select_all = false;
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// Move cursor right by one character.
    pub fn move_right(&mut self) {
        self.select_all = false;
        let max = self.value.chars().count();
        self.cursor = (self.cursor + 1).min(max);
    }

    /// Move cursor to the start of the buffer.
    pub fn move_home(&mut self) {
        self.select_all = false;
        self.cursor = 0;
    }

    /// Move cursor to the end of the buffer.
    pub fn move_end(&mut self) {
        self.select_all = false;
        self.cursor = self.value.chars().count();
    }

    /// Select the entire buffer (`Ctrl+A`).
    pub fn select_all(&mut self) {
        self.select_all = !self.value.is_empty();
        self.cursor = self.value.chars().count();
    }

    /// Apply a keystroke event and optional clipboard text (for `Ctrl/Cmd+V`).
    pub fn handle_key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        ctrl_or_cmd: bool,
        clipboard_text: Option<&str>,
    ) -> TextInputAction {
        if ctrl_or_cmd {
            if key.eq_ignore_ascii_case("a") {
                self.select_all();
                return TextInputAction::None;
            }
            if key.eq_ignore_ascii_case("v") {
                if let Some(clip) = clipboard_text
                    && self.insert_str(clip)
                {
                    return TextInputAction::Changed;
                }
                return TextInputAction::None;
            }
            return TextInputAction::None;
        }

        match key {
            "enter" => TextInputAction::Submit,
            "escape" => {
                self.select_all = false;
                TextInputAction::Escape
            }
            "backspace" => {
                if self.backspace() {
                    TextInputAction::Changed
                } else {
                    TextInputAction::None
                }
            }
            "delete" => {
                if self.delete() {
                    TextInputAction::Changed
                } else {
                    TextInputAction::None
                }
            }
            "left" => {
                self.move_left();
                TextInputAction::None
            }
            "right" => {
                self.move_right();
                TextInputAction::None
            }
            "home" => {
                self.move_home();
                TextInputAction::None
            }
            "end" => {
                self.move_end();
                TextInputAction::None
            }
            "space" => {
                if self.insert_str(" ") {
                    TextInputAction::Changed
                } else {
                    TextInputAction::None
                }
            }
            _ => {
                let candidate = key_char.or_else(|| (key.chars().count() == 1).then_some(key));
                if let Some(text) = candidate
                    && self.insert_str(text)
                {
                    TextInputAction::Changed
                } else {
                    TextInputAction::None
                }
            }
        }
    }

    fn cursor_byte_index(&self) -> usize {
        self.value
            .char_indices()
            .nth(self.cursor)
            .map_or(self.value.len(), |(idx, _)| idx)
    }
}
