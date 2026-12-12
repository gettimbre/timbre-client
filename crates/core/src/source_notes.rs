//! Human text for the non-fatal `degraded` notes providers attach to result
//! pages. Plugins send short `snake_case` codes; those never reach the screen raw.

/// Caption for a `degraded` note, or `None` when it should stay hidden: empty,
/// or a code this client does not know.
#[must_use]
pub fn degraded_caption(note: &str) -> Option<String> {
    let note = note.trim();
    if note.is_empty() {
        return None;
    }
    if let Some(n) = note
        .strip_prefix("limit_capped_at_")
        .and_then(|n| n.parse::<u32>().ok())
    {
        return Some(format!("Showing the top {n} results this source returns."));
    }
    if note == "unfiltered_top_results" {
        return Some("Top matches from this source, not filtered by type.".to_owned());
    }
    let code_like = note
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'));
    (!code_like).then(|| note.to_owned())
}
