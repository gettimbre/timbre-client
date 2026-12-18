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

#[test]
fn provider_degradation_reasons_route_to_clear_toasts_with_sources_action() {
    use timbre_client_core::{RecoveryAction, RecoveryContext, RecoveryRouter, RecoverySurface};
    use timbre_client_kernel::failure::codes;
    use timbre_client_kernel::{ClientFailure, RecoveryKind, server_code};

    let ctx = RecoveryContext::default();

    let blocked = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "This source is rate-limited or blocked by upstream. Retrying automatically in ~5m.",
    )
    .with_http_status(503)
    .with_server_code(server_code::PROVIDERS_UNAVAILABLE)
    .with_server_reason("ip_blocked")
    .with_retry_after_secs(300);
    match RecoveryRouter::route(&blocked, &ctx) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.title, "Source rate-limited / blocked");
            assert!(toast.actions.contains(&RecoveryAction::OpenSources));
        }
        other => panic!("expected degraded toast, got {other:?}"),
    }

    let degraded = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "This source is temporarily degraded and skipped automatically.",
    )
    .with_http_status(503)
    .with_server_code(server_code::PROVIDERS_UNAVAILABLE)
    .with_server_reason("provider_degraded");
    match RecoveryRouter::route(&degraded, &ctx) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.title, "Source temporarily degraded");
            assert!(toast.actions.contains(&RecoveryAction::OpenSources));
        }
        other => panic!("expected degraded toast, got {other:?}"),
    }

    let expired = ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "Your provider session expired. Re-login in Sources to resume.",
    )
    .with_http_status(502)
    .with_server_code(server_code::PROVIDERS_UPSTREAM_ERROR)
    .with_server_reason("auth_expired");
    match RecoveryRouter::route(&expired, &ctx) {
        RecoverySurface::Toast(toast) => {
            assert_eq!(toast.title, "Source auth expired");
            assert!(toast.actions.contains(&RecoveryAction::OpenSources));
        }
        other => panic!("expected auth expired toast, got {other:?}"),
    }
}
