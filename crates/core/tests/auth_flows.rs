//! Setup wizard planning and device polling.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use timbre_client_core::auth_flows::{
    DEFAULT_LOOPBACK_PORT, DevicePollEnd, SetupBadge, build_update, clean_pasted_secret,
    configure_first, first_help_url, group_fields, initial_draft, parse_loopback, redirect_plan,
    run_device_poll, sign_in_label,
};
use timbre_client_kernel::{
    AuthHint, ClientFailure, ConfigField, ConfigRequirement, FailureCode, LinkPoll,
    ProviderAuthKind, ProviderHealth, ProviderSetup, ProviderSetupState, ProviderStatus,
    RecoveryKind,
};

const TEST_FAIL: FailureCode = FailureCode::new("core.test_auth_flows_fail");

fn status(setup: ProviderSetup, linked: bool) -> ProviderStatus {
    ProviderStatus {
        id: "x".to_owned(),
        display_name: "X".to_owned(),
        version: "1".to_owned(),
        auth_kind: ProviderAuthKind::OAuthPkce,
        deliveries: Vec::new(),
        supports_search: true,
        supports_collections: false,
        health: ProviderHealth::Ready,
        health_state: timbre_client_kernel::ProviderHealthState::Healthy,
        degraded_reason: None,
        retry_after_secs: None,
        account_linked: linked,
        account_display: linked.then(|| "ann".to_owned()),
        capabilities: Vec::new(),
        account_optional: false,
        setup,
    }
}

fn field(key: &str, req: ConfigRequirement, secret: bool) -> ConfigField {
    ConfigField {
        key: key.to_owned(),
        label: key.to_owned(),
        secret,
        requirement: req,
        ..ConfigField::default()
    }
}

#[test]
fn badge_follows_setup_state_precedence() {
    let mut s = ProviderSetup::default();
    assert_eq!(SetupBadge::of(&status(s.clone(), false)), SetupBadge::Ready);
    assert_eq!(
        SetupBadge::of(&status(s.clone(), true)).label(),
        "Connected: ann"
    );
    s.missing_playback_config = vec!["K".to_owned()];
    assert_eq!(
        SetupBadge::of(&status(s.clone(), false)),
        SetupBadge::PlaybackKeyMissing
    );
    s.setup_state = ProviderSetupState::NeedsConfig;
    let needs = status(s.clone(), false);
    assert_eq!(SetupBadge::of(&needs), SetupBadge::NeedsSetup);
    assert!(configure_first(&needs));
    s.setup_state = ProviderSetupState::Starting;
    assert_eq!(SetupBadge::of(&status(s.clone(), true)).label(), "Starting");
    s.setup_state = ProviderSetupState::Error;
    assert_eq!(SetupBadge::of(&status(s.clone(), false)), SetupBadge::Error);
    s.enabled = false;
    s.setup_state = ProviderSetupState::Disabled;
    assert_eq!(SetupBadge::of(&status(s, true)).label(), "Disabled");
}

#[test]
fn redirect_prefers_a_configured_loopback_uri_then_the_default_port() {
    let hint = AuthHint::OauthLoopback {
        default_redirect_path: Some("/cb".to_owned()),
        accepts_redirect_uri: true,
    };
    let plan = redirect_plan(&[], &hint);
    assert_eq!(plan.port, DEFAULT_LOOPBACK_PORT);
    assert_eq!(plan.path, "/cb");
    assert!(plan.allow_fallback);

    let mut uri = field("TIMBRE_X_REDIRECT_URI", ConfigRequirement::Optional, false);
    uri.value = Some("http://127.0.0.1:8888/oauth/done?x=1".to_owned());
    let plan = redirect_plan(&[uri], &hint);
    assert_eq!((plan.port, plan.path.as_str()), (8888, "/oauth/done"));
    assert!(!plan.allow_fallback);

    assert_eq!(parse_loopback("http://localhost:1/x"), None);
    assert_eq!(parse_loopback("http://127.0.0.1:0/x"), None);
    assert_eq!(
        parse_loopback("http://127.0.0.1:9"),
        Some((9, "/".to_owned()))
    );
}

#[test]
fn labels_are_brand_agnostic() {
    assert_eq!(
        sign_in_label(&AuthHint::DeviceCode {
            poll_interval_secs: 5
        }),
        "Connect with Code"
    );
    assert_eq!(
        sign_in_label(&AuthHint::PasteSecret { instructions: None }),
        "Link with Token"
    );
}

#[test]
fn fields_group_and_drafts_diff_into_a_config_update() {
    let mut id = field("TIMBRE_X_ID", ConfigRequirement::Required, false);
    let secret = field("TIMBRE_X_SECRET", ConfigRequirement::Playback, true);
    let mut quality = field("TIMBRE_X_Q", ConfigRequirement::Optional, false);
    quality.default_value = Some("hq".to_owned());
    let fields = vec![quality.clone(), secret.clone(), id.clone()];
    let groups = group_fields(&fields);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].0, ConfigRequirement::Required);
    assert_eq!(initial_draft(&quality), "hq");

    let missing = build_update(&fields, &[]).unwrap_err();
    assert_eq!(missing, vec!["TIMBRE_X_ID".to_owned()]);

    let drafts = vec![
        ("TIMBRE_X_ID".to_owned(), " abc ".to_owned()),
        ("TIMBRE_X_Q".to_owned(), "hq".to_owned()),
        ("TIMBRE_X_SECRET".to_owned(), String::new()),
    ];
    let update = build_update(&fields, &drafts).unwrap();
    assert_eq!(update.values.len(), 1);
    assert_eq!(update.values[0].0, "TIMBRE_X_ID");
    assert_eq!(update.values[0].1.as_ref().unwrap().expose(), "abc");

    id.is_set = true;
    id.value = Some("abc".to_owned());
    quality.is_set = true;
    quality.value = Some("lossless".to_owned());
    let fields = vec![id, quality, secret];
    let drafts = vec![
        ("TIMBRE_X_ID".to_owned(), "abc".to_owned()),
        ("TIMBRE_X_Q".to_owned(), String::new()),
        ("TIMBRE_X_SECRET".to_owned(), "s3".to_owned()),
    ];
    let update = build_update(&fields, &drafts).unwrap();
    let keys: Vec<_> = update
        .values
        .iter()
        .map(|(k, v)| (k.as_str(), v.is_some()))
        .collect();
    assert_eq!(keys, vec![("TIMBRE_X_Q", false), ("TIMBRE_X_SECRET", true)]);
}

#[test]
fn pasted_cookie_headers_are_cleaned() {
    assert_eq!(clean_pasted_secret("  Cookie: a=1;\n  b=2  "), "a=1; b=2");
    assert_eq!(clean_pasted_secret("COOKIE:x=y"), "x=y");
    assert_eq!(clean_pasted_secret(" tok\r\n"), "tok");
}

#[test]
fn device_poll_waits_through_pending_until_linked() {
    let calls = Cell::new(0);
    let longest_sleep = Cell::new(Duration::ZERO);
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let linked = run_device_poll(
        || {
            calls.set(calls.get() + 1);
            Ok(match calls.get() {
                1 => LinkPoll::Pending {
                    retry_after_secs: 1,
                    slow_down: false,
                },
                2 => LinkPoll::Pending {
                    retry_after_secs: 1,
                    slow_down: true,
                },
                _ => LinkPoll::Linked(Box::new(status(ProviderSetup::default(), true))),
            })
        },
        |d| {
            longest_sleep.set(longest_sleep.get().max(d));
            std::thread::sleep(d);
        },
        &cancel,
        Duration::ZERO,
        Instant::now() + Duration::from_secs(30),
    )
    .unwrap();
    assert!(linked.account_linked);
    assert_eq!(calls.get(), 3);
    // Summing the requested sleeps undercounts where the OS oversleeps each
    // slice (macOS timer coalescing): the loop then needs fewer slices to
    // cover the same wall-clock wait.
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert!(longest_sleep.get() <= Duration::from_millis(200));
}

#[test]
fn device_poll_stops_on_cancel_expiry_and_refusal() {
    let cancel = AtomicBool::new(true);
    let never = || -> timbre_client_kernel::Fallible<LinkPoll> { unreachable!("cancelled first") };
    let end = run_device_poll(
        never,
        |_| {},
        &cancel,
        Duration::ZERO,
        Instant::now() + Duration::from_secs(5),
    );
    assert!(matches!(end, Err(DevicePollEnd::Cancelled)));

    cancel.store(false, Ordering::Relaxed);
    let end = run_device_poll(
        || {
            Ok(LinkPoll::Pending {
                retry_after_secs: 1,
                slow_down: false,
            })
        },
        std::thread::sleep,
        &cancel,
        Duration::ZERO,
        Instant::now() + Duration::from_millis(300),
    );
    assert!(matches!(end, Err(DevicePollEnd::Expired)));

    let end = run_device_poll(
        || {
            Err(Box::new(ClientFailure::new(
                TEST_FAIL,
                RecoveryKind::Internal,
                "no",
            )))
        },
        |_| {},
        &cancel,
        Duration::ZERO,
        Instant::now() + Duration::from_secs(5),
    );
    assert!(matches!(end, Err(DevicePollEnd::Failed(_))));
}

#[test]
fn paste_help_url_is_the_first_field_that_has_one() {
    let field = |key: &str, url: Option<&str>| ConfigField {
        key: key.to_owned(),
        help_url: url.map(str::to_owned),
        ..ConfigField::default()
    };
    assert_eq!(first_help_url(&[]), None);
    assert_eq!(first_help_url(&[field("A", None)]), None);
    assert_eq!(
        first_help_url(&[
            field("A", None),
            field("B", Some("https://dev.example.com/keys")),
            field("C", Some("https://other.example.com/")),
        ])
        .as_deref(),
        Some("https://dev.example.com/keys")
    );
}
