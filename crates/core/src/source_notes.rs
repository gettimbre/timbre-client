//! Human text for non-fatal provider degradation notes and circuit-breaker
//! status pills/captions. Plugins and servers send short `snake_case` codes;
//! those never reach the screen raw.

use timbre_client_kernel::{ProviderHealthState, ProviderStatus};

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

/// Compact duration label for circuit-breaker retry countdowns (e.g. `~5m`, `45s`).
#[must_use]
pub fn format_retry_after(secs: u64) -> String {
    if secs >= 60 {
        format!("~{}m", secs.div_ceil(60))
    } else {
        format!("{}s", secs.max(1))
    }
}

/// Short pill label for a non-healthy provider runtime state, or `None` when healthy.
#[must_use]
pub const fn provider_health_pill_label(state: ProviderHealthState) -> Option<&'static str> {
    match state {
        ProviderHealthState::Healthy => None,
        ProviderHealthState::AuthExpired => Some("Auth expired"),
        ProviderHealthState::IpBlocked => Some("Rate-limited / Blocked"),
        ProviderHealthState::Degraded => Some("Degraded"),
    }
}

/// Calm single-line explanation shown under a degraded provider card in Sources.
#[must_use]
pub fn provider_health_note(status: &ProviderStatus) -> Option<String> {
    if !status.setup.enabled || status.health_state == ProviderHealthState::Healthy {
        return None;
    }
    let retry = status
        .retry_after_secs
        .map_or_default(|s| format!(" Retries in {}.", format_retry_after(s)));
    let base = match status.health_state {
        ProviderHealthState::Healthy => return None,
        ProviderHealthState::AuthExpired => {
            "Session or cookies expired. Re-login to resume this source.".to_owned()
        }
        ProviderHealthState::IpBlocked => {
            "Rate-limited or blocked by upstream; skipped automatically.".to_owned()
        }
        ProviderHealthState::Degraded => status
            .degraded_reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map_or_else(
                || "Temporarily degraded; skipped automatically.".to_owned(),
                |reason| format!("Temporarily degraded ({reason})."),
            ),
    };
    if status.health_state == ProviderHealthState::AuthExpired {
        Some(base)
    } else {
        Some(format!("{base}{retry}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_kernel::{ProviderAuthKind, ProviderHealth, ProviderSetup};

    fn provider_with(
        state: ProviderHealthState,
        reason: Option<&str>,
        retry_after_secs: Option<u64>,
    ) -> ProviderStatus {
        ProviderStatus {
            id: "ytm".to_owned(),
            display_name: "YouTube Music".to_owned(),
            version: "0.2.0".to_owned(),
            auth_kind: ProviderAuthKind::Cookies,
            deliveries: Vec::new(),
            supports_search: true,
            supports_collections: true,
            health: ProviderHealth::Ready,
            health_state: state,
            degraded_reason: reason.map(str::to_owned),
            retry_after_secs,
            account_linked: true,
            account_display: Some("alice".to_owned()),
            capabilities: Vec::new(),
            account_optional: false,
            setup: ProviderSetup::default(),
        }
    }

    #[test]
    fn formats_health_pills_and_notes_clearly() {
        assert_eq!(
            provider_health_pill_label(ProviderHealthState::Healthy),
            None
        );
        assert_eq!(
            provider_health_pill_label(ProviderHealthState::AuthExpired),
            Some("Auth expired")
        );
        assert_eq!(
            provider_health_pill_label(ProviderHealthState::IpBlocked),
            Some("Rate-limited / Blocked")
        );
        assert_eq!(
            provider_health_pill_label(ProviderHealthState::Degraded),
            Some("Degraded")
        );

        assert_eq!(
            provider_health_note(&provider_with(ProviderHealthState::Healthy, None, None)),
            None
        );
        let auth_note = provider_health_note(&provider_with(
            ProviderHealthState::AuthExpired,
            None,
            Some(300),
        ))
        .expect("auth note");
        assert!(auth_note.contains("Re-login"));

        let blocked_note = provider_health_note(&provider_with(
            ProviderHealthState::IpBlocked,
            None,
            Some(300),
        ))
        .expect("blocked note");
        assert!(blocked_note.contains("Rate-limited or blocked"));
        assert!(blocked_note.contains("~5m"));

        let degraded_note = provider_health_note(&provider_with(
            ProviderHealthState::Degraded,
            Some("upstream timeout"),
            Some(45),
        ))
        .expect("degraded note");
        assert!(degraded_note.contains("upstream timeout"));
        assert!(degraded_note.contains("45s"));
    }
}
