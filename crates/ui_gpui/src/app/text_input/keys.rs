//! Keystroke dispatch for [`TextInputState`]. Letter chords match by key
//! position (see `physical_key`), so they work under Cyrillic layouts.

use super::buffer::TextInputState;
use crate::app::physical_key::us_key;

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

/// Modifier keys that change what an editing key does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditMods {
    /// Ctrl on Windows and Linux, Cmd on macOS.
    pub ctrl_or_cmd: bool,
    /// Shift extends the selection with the caret.
    pub shift: bool,
}

/// Clipboard chords the view handles itself, since they need the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardChord {
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
    /// Ctrl+V.
    Paste,
}

/// The clipboard chord `key` forms with Ctrl or Cmd held.
pub fn clipboard_chord(key: &str, ctrl_or_cmd: bool) -> Option<ClipboardChord> {
    if !ctrl_or_cmd {
        return None;
    }
    match us_key(key)? {
        'c' => Some(ClipboardChord::Copy),
        'x' => Some(ClipboardChord::Cut),
        'v' => Some(ClipboardChord::Paste),
        _ => None,
    }
}

const fn changed(did: bool) -> TextInputAction {
    if did {
        TextInputAction::Changed
    } else {
        TextInputAction::None
    }
}

impl TextInputState {
    /// Apply a keystroke without Shift; see [`Self::handle_keypress`].
    pub fn handle_key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        ctrl_or_cmd: bool,
        clipboard_text: Option<&str>,
    ) -> TextInputAction {
        let mods = EditMods {
            ctrl_or_cmd,
            shift: false,
        };
        self.handle_keypress(key, key_char, mods, clipboard_text)
    }

    /// Apply a keystroke event and optional clipboard text (for `Ctrl/Cmd+V`).
    pub fn handle_keypress(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        mods: EditMods,
        clipboard_text: Option<&str>,
    ) -> TextInputAction {
        let shift = mods.shift;
        if mods.ctrl_or_cmd {
            return match key {
                "backspace" => changed(self.delete_word_back()),
                "delete" => changed(self.delete_word_forward()),
                "left" => {
                    self.move_word_left(shift);
                    TextInputAction::None
                }
                "right" => {
                    self.move_word_right(shift);
                    TextInputAction::None
                }
                "home" | "end" => {
                    self.move_to(if key == "home" { 0 } else { usize::MAX }, shift);
                    TextInputAction::None
                }
                _ => match us_key(key) {
                    Some('a') => {
                        self.select_all();
                        TextInputAction::None
                    }
                    Some('v') => changed(clipboard_text.is_some_and(|clip| self.insert_str(clip))),
                    _ => TextInputAction::None,
                },
            };
        }
        match key {
            "enter" => TextInputAction::Submit,
            "escape" => {
                self.clear_selection();
                TextInputAction::Escape
            }
            "backspace" => changed(self.backspace()),
            "delete" => changed(self.delete()),
            "left" => {
                self.move_left(shift);
                TextInputAction::None
            }
            "right" => {
                self.move_right(shift);
                TextInputAction::None
            }
            "home" | "end" => {
                self.move_to(if key == "home" { 0 } else { usize::MAX }, shift);
                TextInputAction::None
            }
            "space" => changed(self.insert_str(" ")),
            _ => {
                let candidate = key_char.or_else(|| (key.chars().count() == 1).then_some(key));
                changed(candidate.is_some_and(|text| self.insert_str(text)))
            }
        }
    }
}

/// Whether the input consumes `key`; anything else bubbles to the app's shortcuts.
pub(crate) fn is_handled_input_key(key: &str, key_char: Option<&str>, ctrl_or_cmd: bool) -> bool {
    let editing = matches!(
        key,
        "backspace" | "delete" | "left" | "right" | "home" | "end"
    );
    if ctrl_or_cmd {
        return editing || matches!(us_key(key), Some('a' | 'v'));
    }
    editing
        || matches!(key, "enter" | "escape" | "space")
        || key_char.is_some()
        || key.chars().count() == 1
}

#[cfg(test)]
mod tests {
    use super::is_handled_input_key;

    #[test]
    fn ctrl_word_keys_and_layout_chords_are_consumed_by_the_input() {
        for key in ["backspace", "delete", "left", "right", "home", "end"] {
            assert!(is_handled_input_key(key, None, true), "ctrl+{key}");
        }
        for key in ["a", "v", "\u{0424}", "\u{043c}"] {
            assert!(is_handled_input_key(key, None, true), "ctrl+{key}");
        }
        assert!(
            !is_handled_input_key("\u{043b}", None, true),
            "ctrl+k opens search"
        );
        assert!(!is_handled_input_key("up", None, true));
    }
}
