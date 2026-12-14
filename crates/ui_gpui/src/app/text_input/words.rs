//! Windows edit-control word stops: a run of letters and digits, a run of
//! other symbols, and the spaces after either form one stop.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Symbol,
}

fn class(ch: char) -> Class {
    if ch.is_whitespace() {
        Class::Space
    } else if ch.is_alphanumeric() || ch == '_' {
        Class::Word
    } else {
        Class::Symbol
    }
}

fn class_at(chars: &[char], idx: usize) -> Option<Class> {
    chars.get(idx).copied().map(class)
}

/// Where Ctrl+Left lands from `from`: back over spaces, then over one run.
pub(crate) fn word_left(chars: &[char], from: usize) -> usize {
    let mut idx = from.min(chars.len());
    while idx > 0 && class_at(chars, idx - 1) == Some(Class::Space) {
        idx -= 1;
    }
    let Some(run) = idx.checked_sub(1).and_then(|prev| class_at(chars, prev)) else {
        return idx;
    };
    while idx > 0 && class_at(chars, idx - 1) == Some(run) {
        idx -= 1;
    }
    idx
}

/// Where Ctrl+Right lands from `from`: over one run, then over the spaces
/// after it, so the caret stops at the start of the next word.
pub(crate) fn word_right(chars: &[char], from: usize) -> usize {
    let mut idx = from.min(chars.len());
    if let Some(run) = class_at(chars, idx).filter(|c| *c != Class::Space) {
        while class_at(chars, idx) == Some(run) {
            idx += 1;
        }
    }
    while class_at(chars, idx) == Some(Class::Space) {
        idx += 1;
    }
    idx
}
