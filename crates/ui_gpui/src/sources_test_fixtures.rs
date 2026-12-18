//! Provider statuses shared by the headless `Route::Sources` and library tests.

use timbre_client_kernel::{
    AuthHint, ConfigField, ConfigRequirement, Delivery, ProviderAuthKind, ProviderHealth,
    ProviderSetup, ProviderSetupState, ProviderStatus,
};

pub(crate) fn sample_providers(count: usize) -> Vec<ProviderStatus> {
    (0..count)
        .map(|i| ProviderStatus {
            id: format!("prov-{i:02}"),
            display_name: format!("Provider {i:02}"),
            version: "1.0.0".to_owned(),
            auth_kind: ProviderAuthKind::TokenPaste,
            deliveries: vec![Delivery::Bytes],
            supports_search: true,
            supports_collections: true,
            health: ProviderHealth::Ready,
            health_state: timbre_client_kernel::ProviderHealthState::Healthy,
            degraded_reason: None,
            retry_after_secs: None,
            account_linked: false,
            account_display: None,
            capabilities: Vec::new(),
            account_optional: false,
            setup: ProviderSetup {
                enabled: true,
                setup_state: ProviderSetupState::Ready,
                config_fields: (0..4)
                    .map(|k| ConfigField {
                        key: format!("TIMBRE_KEY_{k}"),
                        label: format!("Setting {k}"),
                        secret: k == 0,
                        requirement: ConfigRequirement::Optional,
                        placeholder: Some("placeholder".to_owned()),
                        default_value: None,
                        help_text: Some("Helpful explanation for this setting.".to_owned()),
                        help_url: None,
                        setup_steps: vec![
                            "Open provider dashboard".to_owned(),
                            "Copy the value".to_owned(),
                        ],
                        is_set: false,
                        value: None,
                    })
                    .collect(),
                missing_required_config: Vec::new(),
                missing_playback_config: Vec::new(),
                auth_hints: vec![AuthHint::PasteSecret {
                    instructions: Some("Paste your token below.".to_owned()),
                }],
                last_error: None,
            },
        })
        .collect()
}
