//! Degraded-note captions for provider result pages.

use timbre_client_core::source_notes::degraded_caption;

#[test]
fn known_codes_read_as_sentences() {
    assert_eq!(
        degraded_caption("limit_capped_at_10").as_deref(),
        Some("Showing the top 10 results this source returns.")
    );
    assert_eq!(
        degraded_caption(" unfiltered_top_results ").as_deref(),
        Some("Top matches from this source, not filtered by type.")
    );
}

#[test]
fn unknown_codes_and_blanks_stay_hidden() {
    for note in [
        "",
        "   ",
        "limit_capped_at_x",
        "partial_results",
        "plugin.slow",
    ] {
        assert_eq!(degraded_caption(note), None, "{note:?}");
    }
}

#[test]
fn human_sentences_pass_through() {
    assert_eq!(
        degraded_caption("Results are limited while the source recovers.").as_deref(),
        Some("Results are limited while the source recovers.")
    );
}
