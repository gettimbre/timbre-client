//! Mock HTTP tests for the provider setup wizard routes: lenient
//! `config_fields`/`auth_hints` parsing, `PUT /config`, `POST /enabled`,
//! `auth/start` with a loopback redirect, and device polling through `409`.

mod provider_mock;

use http::{Response, StatusCode};
use http_body_util::Full;
use provider_mock::{empty, find, json, not_found, serve};
use std::sync::atomic::{AtomicUsize, Ordering};
use timbre_client_kernel::{
    AuthHint, Backend, CaptureKind, ConfigRequirement, ConfigUpdate, LinkCompletion, LinkPoll,
    ProviderSetupPort, ProviderSetupState, RecoveryKind, Secret,
};

const SETUP: &str = r#""enabled":true,"setup_state":"needs_config",
"config_fields":[
 {"key":"TIMBRE_X_APP_ID","label":"App id","requirement":"required","help_url":"https://dev.example/apps","setup_steps":["Create an app","Copy the id"],"is_set":false},
 {"key":"TIMBRE_X_APP_SECRET","label":"App secret","secret":true,"requirement":"playback","is_set":true,"value":"leak"},
 {"key":"TIMBRE_X_QUALITY","label":"","default_value":"hq","requirement":"bogus","help_url":"http://insecure"}
],
"missing_required_config":["TIMBRE_X_APP_ID"],
"missing_playback_config":[],
"auth_hints":[
 {"kind":"oauth_loopback","default_redirect_path":"/callback","accepts_redirect_uri":true},
 {"kind":"device_code","poll_interval_secs":500},
 {"kind":"browser_session","login_url":"https://login.example/","cookie_domain":".example","capture_kind":"cookie_value","cookie_names":["sid"],"allow_embedded_webview":false,"instructions":"Log in"},
 {"kind":"browser_session","login_url":"https://login.example/","cookie_domain":".example","capture_kind":"network_header"},
 {"kind":"future_magic"},
 {"kind":"paste_secret"}
],
"last_error":"plugin.checksum_mismatch: boom""#;

static POLLS: AtomicUsize = AtomicUsize::new(0);

fn route(method: &str, path: &str) -> Response<Full<bytes::Bytes>> {
    match (method, path) {
        ("GET", "/api/v1/providers") => json(
            StatusCode::OK,
            format!(
                r#"{{"providers":[{{"id":"x","display_name":"X","version":"1","auth_kind":"oauth_pkce","health":"disabled",{SETUP}}},{{"id":"old","display_name":"Old","version":"1","auth_kind":"none","health":"ready"}},{{"id":"boot","display_name":"Boot","version":"0.1.6","auth_kind":"none","health":"starting","enabled":true,"setup_state":"starting"}}]}}"#
            ),
        ),
        ("GET" | "PUT", "/api/v1/providers/x/config")
        | ("POST", "/api/v1/providers/x/enabled")
        | ("DELETE", "/api/v1/providers/x/config/TIMBRE_X_APP_SECRET") => {
            json(StatusCode::OK, format!(r#"{{"id":"x",{SETUP}}}"#))
        }
        ("DELETE", "/api/v1/providers/x") => empty(StatusCode::NO_CONTENT, &[]),
        ("GET", "/api/v1/providers/y/config") => json(
            StatusCode::FORBIDDEN,
            r#"{"error":{"code":"providers.forbidden","message":"No."}}"#.to_owned(),
        ),
        ("POST", "/api/v1/providers/x/auth/start") => json(
            StatusCode::OK,
            r#"{"kind":"oauth_url","url":"https://auth.example/?a=1","state":"st"}"#.to_owned(),
        ),
        ("POST", "/api/v1/providers/x/auth/complete") => {
            match POLLS.fetch_add(1, Ordering::SeqCst) {
                0 => Response::builder()
                    .status(StatusCode::CONFLICT)
                    .header("retry-after", "7")
                    .header("x-timbre-error-code", "plugin.auth_pending")
                    .body(Full::new(bytes::Bytes::from_static(
                        br#"{"error":{"code":"plugin.auth_pending","message":"wait"}}"#,
                    )))
                    .unwrap_or_else(|_| Response::new(Full::new(bytes::Bytes::new()))),
                1 => json(
                    StatusCode::CONFLICT,
                    r#"{"error":{"code":"plugin.auth_slow_down","message":"slow","retry_after_secs":10}}"#.to_owned(),
                ),
                _ => json(
                    StatusCode::OK,
                    r#"{"id":"x","display_name":"X","version":"1","auth_kind":"device_code","health":"ready","account_linked":true,"setup_state":"linked"}"#.to_owned(),
                ),
            }
        }
        _ => not_found(),
    }
}

#[test]
fn providers_list_parses_setup_fields_leniently_and_old_servers_default() {
    let (backend, _log) = serve(route);
    let list = backend.providers().unwrap();
    let x = &list[0].setup;
    assert!(x.enabled);
    assert_eq!(x.setup_state, ProviderSetupState::NeedsConfig);
    assert_eq!(x.config_fields.len(), 3);
    assert_eq!(x.config_fields[0].requirement, ConfigRequirement::Required);
    assert_eq!(x.config_fields[0].setup_steps.len(), 2);
    assert_eq!(
        x.config_fields[0].help_url.as_deref(),
        Some("https://dev.example/apps")
    );
    assert!(x.config_fields[1].secret && x.config_fields[1].value.is_none());
    assert_eq!(x.config_fields[2].requirement, ConfigRequirement::Optional);
    assert_eq!(x.config_fields[2].label, "TIMBRE_X_QUALITY");
    assert!(x.config_fields[2].help_url.is_none());
    assert_eq!(x.auth_hints.len(), 4, "unknown and incomplete hints drop");
    assert!(matches!(
        x.auth_hints[1],
        AuthHint::DeviceCode {
            poll_interval_secs: 60
        }
    ));
    let AuthHint::BrowserSession(b) = &x.auth_hints[2] else {
        unreachable!("third hint is a browser session");
    };
    assert_eq!(b.capture_kind, CaptureKind::CookieValue);
    assert!(!b.allow_embedded_webview);
    assert!(matches!(x.auth_hints[3], AuthHint::PasteSecret { .. }));
    assert!(
        x.last_error
            .as_deref()
            .is_some_and(|e| e.contains("checksum"))
    );

    let old = &list[1].setup;
    assert!(old.enabled && old.config_fields.is_empty() && old.auth_hints.is_empty());
    assert_eq!(old.setup_state, ProviderSetupState::Ready);

    let boot = &list[2].setup;
    assert!(boot.enabled);
    assert_eq!(boot.setup_state, ProviderSetupState::Starting);
}

#[test]
fn config_writes_send_the_contract_bodies() {
    let (backend, log) = serve(route);
    let update = ConfigUpdate {
        values: vec![
            (
                "TIMBRE_X_APP_ID".to_owned(),
                Some(Secret::new("abc".to_owned())),
            ),
            ("TIMBRE_X_QUALITY".to_owned(), None),
        ],
    };
    let cfg = backend.put_provider_config("x", &update).unwrap();
    assert_eq!(cfg.id, "x");
    let put = find(&log, "PUT", "/api/v1/providers/x/config").unwrap();
    assert_eq!(put.content_type.as_deref(), Some("application/json"));
    assert_eq!(
        put.body,
        r#"{"values":{"TIMBRE_X_APP_ID":"abc","TIMBRE_X_QUALITY":null}}"#
    );

    backend.set_provider_enabled("x", false).unwrap();
    let en = find(&log, "POST", "/api/v1/providers/x/enabled").unwrap();
    assert_eq!(en.body, r#"{"enabled":false}"#);

    backend
        .delete_provider_config_key("x", "TIMBRE_X_APP_SECRET")
        .unwrap();
    assert!(
        find(
            &log,
            "DELETE",
            "/api/v1/providers/x/config/TIMBRE_X_APP_SECRET"
        )
        .is_some()
    );

    backend.unlink_provider("x").unwrap();

    let denied = backend.provider_config("y").unwrap_err();
    assert_eq!(denied.server_code.as_deref(), Some("providers.forbidden"));
    assert_eq!(denied.recovery, RecoveryKind::Internal);
}

#[test]
fn auth_start_carries_redirect_and_device_poll_reads_pending_then_links() {
    let (backend, log) = serve(route);
    backend
        .start_provider_auth(
            "x",
            Some("oauth_pkce"),
            Some("http://127.0.0.1:43821/callback"),
        )
        .unwrap();
    let start = find(&log, "POST", "/api/v1/providers/x/auth/start").unwrap();
    assert_eq!(
        start.body,
        r#"{"method":"oauth_pkce","redirect_uri":"http://127.0.0.1:43821/callback"}"#
    );

    let completion = LinkCompletion {
        method: "device_code".to_owned(),
        secret: Secret::new("poll".to_owned()),
        state: None,
    };
    assert_eq!(
        backend.poll_provider_auth("x", &completion).unwrap(),
        LinkPoll::Pending {
            retry_after_secs: 7,
            slow_down: false
        }
    );
    assert_eq!(
        backend.poll_provider_auth("x", &completion).unwrap(),
        LinkPoll::Pending {
            retry_after_secs: 10,
            slow_down: true
        }
    );
    let LinkPoll::Linked(status) = backend.poll_provider_auth("x", &completion).unwrap() else {
        unreachable!("third poll links");
    };
    assert!(status.account_linked);
    assert_eq!(status.setup.setup_state, ProviderSetupState::Linked);
}
