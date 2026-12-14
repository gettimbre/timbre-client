//! Word editing, Shift selection and layout-independent chords in the
//! headless text buffer.

use timbre_ui_gpui::app::text_input::{
    ClipboardChord, EditMods, TextInputAction, TextInputState, clipboard_chord,
};

const CTRL: EditMods = EditMods {
    ctrl_or_cmd: true,
    shift: false,
};
const CTRL_SHIFT: EditMods = EditMods {
    ctrl_or_cmd: true,
    shift: true,
};
const SHIFT: EditMods = EditMods {
    ctrl_or_cmd: false,
    shift: true,
};

fn press(input: &mut TextInputState, key: &str, mods: EditMods) -> TextInputAction {
    input.handle_keypress(key, None, mods, None)
}

fn at(value: &str, cursor: usize) -> TextInputState {
    let mut input = TextInputState::with_value("Search", value, false);
    input.set_cursor(cursor);
    input
}

#[test]
fn ctrl_backspace_deletes_back_to_the_previous_word_stop() {
    let mut input = at("hello big world", 15);
    assert_eq!(
        press(&mut input, "backspace", CTRL),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "hello big ");
    assert_eq!(
        press(&mut input, "backspace", CTRL),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "hello ");
    assert_eq!(input.cursor(), 6);

    let mut mid = at("hello world", 8);
    press(&mut mid, "backspace", CTRL);
    assert_eq!(mid.value(), "hello rld");
    assert_eq!(mid.cursor(), 6);

    let mut start = at("hello", 0);
    assert_eq!(press(&mut start, "backspace", CTRL), TextInputAction::None);
    assert_eq!(start.value(), "hello");
}

#[test]
fn ctrl_delete_deletes_the_next_word_and_its_spaces() {
    let mut input = at("hello big world", 0);
    assert_eq!(press(&mut input, "delete", CTRL), TextInputAction::Changed);
    assert_eq!(input.value(), "big world");
    press(&mut input, "delete", CTRL);
    assert_eq!(input.value(), "world");
    press(&mut input, "delete", CTRL);
    assert_eq!(input.value(), "");
    assert_eq!(press(&mut input, "delete", CTRL), TextInputAction::None);
}

#[test]
fn ctrl_arrows_stop_at_word_starts_and_treat_symbols_as_their_own_word() {
    let mut input = at("foo.bar  baz", 0);
    let mut stops = Vec::new();
    for _ in 0..5 {
        press(&mut input, "right", CTRL);
        stops.push(input.cursor());
    }
    assert_eq!(stops, [3, 4, 9, 12, 12]);
    let mut back = Vec::new();
    for _ in 0..5 {
        press(&mut input, "left", CTRL);
        back.push(input.cursor());
    }
    assert_eq!(back, [9, 4, 3, 0, 0]);
}

#[test]
fn cyrillic_words_move_and_delete_as_whole_words() {
    // "privet mir" in Russian, with a Ukrainian word on the end.
    let mut input = at(
        "\u{043f}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442} \u{043c}\u{0438}\u{0440} \u{0457}\u{0436}\u{0430}",
        0,
    );
    press(&mut input, "right", CTRL);
    assert_eq!(input.cursor(), 7);
    press(&mut input, "right", CTRL);
    assert_eq!(input.cursor(), 11);
    press(&mut input, "delete", CTRL);
    assert_eq!(
        input.value(),
        "\u{043f}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442} \u{043c}\u{0438}\u{0440} "
    );
    press(&mut input, "backspace", CTRL);
    assert_eq!(
        input.value(),
        "\u{043f}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442} "
    );
    assert_eq!(input.cursor(), 7);
}

#[test]
fn shift_extends_the_selection_by_words_and_characters() {
    let mut input = at("alpha beta gamma", 6);
    press(&mut input, "right", CTRL_SHIFT);
    assert_eq!(input.selection(), Some((6, 11)));
    press(&mut input, "right", SHIFT);
    assert_eq!(input.selection(), Some((6, 12)));
    assert_eq!(input.copy_text().as_deref(), Some("beta g"));
    let (head, selected, tail, caret_first) = input.display_runs();
    assert_eq!(
        (head.as_str(), selected.as_str(), tail.as_str()),
        ("alpha ", "beta g", "amma")
    );
    assert!(!caret_first);

    press(&mut input, "left", CTRL_SHIFT);
    assert_eq!(input.selection(), Some((6, 11)));
    press(&mut input, "left", CTRL_SHIFT);
    press(&mut input, "left", CTRL_SHIFT);
    assert_eq!(input.selection(), Some((0, 6)));
    assert!(input.display_runs().3);

    assert_eq!(input.cut_text().as_deref(), Some("alpha "));
    assert_eq!(input.value(), "beta gamma");
    assert_eq!(input.cursor(), 0);
}

#[test]
fn typing_or_deleting_replaces_the_selection_and_plain_arrows_collapse_it() {
    let mut input = at("alpha beta", 0);
    press(&mut input, "right", CTRL_SHIFT);
    assert_eq!(
        input.handle_keypress("x", Some("x"), EditMods::default(), None),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "xbeta");

    let mut sel = at("alpha beta", 10);
    press(&mut sel, "left", CTRL_SHIFT);
    press(&mut sel, "left", EditMods::default());
    assert_eq!((sel.cursor(), sel.selection()), (6, None));

    let mut del = at("alpha beta", 10);
    press(&mut del, "home", SHIFT);
    press(&mut del, "backspace", CTRL);
    assert_eq!(del.value(), "");
}

#[test]
fn masked_values_are_one_word() {
    let mut secret = TextInputState::with_value("Key", "tbk one two", true);
    press(&mut secret, "left", CTRL);
    assert_eq!(secret.cursor(), 0);
    press(&mut secret, "right", CTRL);
    assert_eq!(secret.cursor(), 11);
    press(&mut secret, "backspace", CTRL);
    assert_eq!(secret.value(), "");
}

#[test]
fn chords_under_the_russian_layout_match_by_key_position() {
    // gpui reports Ctrl+A under the Russian layout as key "\u{0424}" (or its lowercase).
    for (key, chord) in [
        ("\u{0421}", ClipboardChord::Copy),
        ("\u{0441}", ClipboardChord::Copy),
        ("\u{0427}", ClipboardChord::Cut),
        ("\u{041c}", ClipboardChord::Paste),
        ("c", ClipboardChord::Copy),
        ("X", ClipboardChord::Cut),
        ("v", ClipboardChord::Paste),
    ] {
        assert_eq!(clipboard_chord(key, true), Some(chord), "{key}");
        assert_eq!(clipboard_chord(key, false), None, "{key}");
    }
    assert_eq!(clipboard_chord("\u{0444}", true), None);

    let mut input = at("one two", 7);
    assert_eq!(press(&mut input, "\u{0424}", CTRL), TextInputAction::None);
    assert!(input.is_all_selected());
    assert_eq!(
        input.handle_keypress("\u{041c}", None, CTRL, Some("pasted")),
        TextInputAction::Changed
    );
    assert_eq!(input.value(), "pasted");
    assert_eq!(press(&mut input, "\u{0444}", CTRL), TextInputAction::None);
    assert_eq!(input.cut_text().as_deref(), Some("pasted"));
    assert_eq!(input.value(), "");
}
