//! Pure headless-testable text buffer and cursor state (`TextInputState`).

use super::words;

/// Pure headless-testable text buffer and cursor state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInputState {
    value: String,
    /// Character index (`0..=chars().count()`).
    cursor: usize,
    /// The other end of the selection; the selection is empty when it equals `cursor`.
    anchor: Option<usize>,
    masked: bool,
    placeholder: String,
}

impl TextInputState {
    /// Construct an empty text input state.
    pub fn new(placeholder: impl Into<String>, masked: bool) -> Self {
        Self::with_value(placeholder, String::new(), masked)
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
            anchor: None,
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

    /// Selected character range `start..end`, if any.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|a| *a != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    /// Whether the entire non-empty text is selected (`Ctrl+A`).
    pub fn is_all_selected(&self) -> bool {
        self.selection() == Some((0, self.len()))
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
        self.cursor = self.len();
        self.anchor = None;
    }

    /// Clear all text and reset cursor to `0`.
    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
        self.anchor = None;
    }

    /// Clear the selection without changing cursor position or text.
    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    /// Position cursor at `char_idx` (clamped to `0..=chars().count()`) and clear selection.
    pub fn set_cursor(&mut self, char_idx: usize) {
        self.anchor = None;
        self.cursor = char_idx.min(self.len());
    }

    /// Clipboard copy text: the selection, or the whole value without one
    /// (`None` when masked or empty).
    pub fn copy_text(&self) -> Option<String> {
        if self.masked || self.value.is_empty() {
            return None;
        }
        Some(self.selection().map_or_else(
            || self.value.clone(),
            |(start, end)| self.slice(start, end).to_owned(),
        ))
    }

    /// Cut the selection, or the whole value without one (`None` when masked or empty).
    pub fn cut_text(&mut self) -> Option<String> {
        let copied = self.copy_text()?;
        if self.selection().is_some() {
            self.delete_selection();
        } else {
            self.clear();
        }
        Some(copied)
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
        (
            self.display(0, self.cursor),
            self.display(self.cursor, self.len()),
        )
    }

    /// Display text as `(head, selected, tail)`; the caret sits at the start
    /// of `selected` when `caret_first` is set, else at its end.
    pub fn display_runs(&self) -> (String, String, String, bool) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        (
            self.display(0, start),
            self.display(start, end),
            self.display(end, self.len()),
            self.cursor == start,
        )
    }

    /// Insert text at cursor (stripping CR/LF), replacing the selection.
    pub fn insert_str(&mut self, text: &str) -> bool {
        let cleaned: String = text
            .chars()
            .filter(|&ch| ch != '\r' && ch != '\n' && !ch.is_control())
            .collect();
        if cleaned.is_empty() {
            return false;
        }
        self.delete_selection();
        let byte_idx = self.byte_index(self.cursor);
        self.value.insert_str(byte_idx, &cleaned);
        self.cursor = self.cursor.saturating_add(cleaned.chars().count());
        true
    }

    /// Delete the selection, or one character before the cursor.
    pub fn backspace(&mut self) -> bool {
        self.delete_selection() || self.remove_to(self.cursor.saturating_sub(1))
    }

    /// Delete the selection, or one character after the cursor.
    pub fn delete(&mut self) -> bool {
        self.delete_selection() || self.remove_to((self.cursor + 1).min(self.len()))
    }

    /// Delete the selection, or back to the previous word stop (`Ctrl+Backspace`).
    pub fn delete_word_back(&mut self) -> bool {
        self.delete_selection() || self.remove_to(self.word_stop_left())
    }

    /// Delete the selection, or up to the next word stop (`Ctrl+Delete`).
    pub fn delete_word_forward(&mut self) -> bool {
        self.delete_selection() || self.remove_to(self.word_stop_right())
    }

    /// Move the caret to `target`, extending the selection when `extend`.
    pub fn move_to(&mut self, target: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = target.min(self.len());
    }

    /// Left arrow: collapse a selection to its start, else one character back.
    pub fn move_left(&mut self, extend: bool) {
        let target = match self.selection() {
            Some((start, _)) if !extend => start,
            _ => self.cursor.saturating_sub(1),
        };
        self.move_to(target, extend);
    }

    /// Right arrow: collapse a selection to its end, else one character on.
    pub fn move_right(&mut self, extend: bool) {
        let target = match self.selection() {
            Some((_, end)) if !extend => end,
            _ => self.cursor + 1,
        };
        self.move_to(target, extend);
    }

    /// `Ctrl+Left`.
    pub fn move_word_left(&mut self, extend: bool) {
        self.move_to(self.word_stop_left(), extend);
    }

    /// `Ctrl+Right`.
    pub fn move_word_right(&mut self, extend: bool) {
        self.move_to(self.word_stop_right(), extend);
    }

    /// Select the entire buffer (`Ctrl+A`).
    pub fn select_all(&mut self) {
        self.anchor = (!self.value.is_empty()).then_some(0);
        self.cursor = self.len();
    }

    fn len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map_or(self.value.len(), |(idx, _)| idx)
    }

    fn slice(&self, start: usize, end: usize) -> &str {
        self.value
            .get(self.byte_index(start)..self.byte_index(end))
            .unwrap_or("")
    }

    fn display(&self, start: usize, end: usize) -> String {
        if self.masked {
            "\u{2022}".repeat(end.saturating_sub(start))
        } else {
            self.slice(start, end).to_owned()
        }
    }

    /// Remove the text between the cursor and `other`, leaving the cursor at the start.
    fn remove_to(&mut self, other: usize) -> bool {
        let (start, end) = (self.cursor.min(other), self.cursor.max(other));
        if start == end {
            return false;
        }
        let range = self.byte_index(start)..self.byte_index(end);
        self.value.replace_range(range, "");
        self.cursor = start;
        self.anchor = None;
        true
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.cursor = end;
        self.remove_to(start)
    }

    // A masked value is one word, so word keys cannot reveal where its spaces are.
    fn word_stop_left(&self) -> usize {
        if self.masked {
            return 0;
        }
        let chars: Vec<char> = self.value.chars().collect();
        words::word_left(&chars, self.cursor)
    }

    fn word_stop_right(&self) -> usize {
        if self.masked {
            return self.len();
        }
        let chars: Vec<char> = self.value.chars().collect();
        words::word_right(&chars, self.cursor)
    }
}
