//! Cookie and header capture matching for browser-session hints.

use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use timbre_client_kernel::{BrowserSessionHint, CaptureKind, Secret};
use timbre_edge_auth::{
    CaptureError, Cookie, capture_session, domain_matches, evaluate_cookies, is_safe_login_url,
    is_scoped_cookie_domain, match_header, parse_cookies,
};

fn plain(secret: Option<Secret<String>>) -> Option<String> {
    secret.map(Secret::into_inner)
}

fn hint(kind: CaptureKind, names: &[&str]) -> BrowserSessionHint {
    BrowserSessionHint {
        login_url: "https://login.example.com/".to_owned(),
        cookie_domain: ".example.com".to_owned(),
        capture_kind: kind,
        cookie_names: names.iter().map(|s| (*s).to_owned()).collect(),
        header_name: Some("Authorization".to_owned()),
        url_prefix: Some("https://api.example.com/v1/".to_owned()),
        allow_embedded_webview: true,
        instructions: String::new(),
    }
}

fn cookie(name: &str, value: &str, domain: &str) -> Cookie {
    Cookie {
        name: name.to_owned(),
        value: value.to_owned(),
        domain: domain.to_owned(),
    }
}

#[test]
fn domains_match_subdomains_both_ways_but_not_lookalikes() {
    assert!(domain_matches(".example.com", ".example.com"));
    assert!(domain_matches("login.example.com", ".example.com"));
    assert!(domain_matches(".example.com", "music.example.com"));
    assert!(!domain_matches("badexample.com", ".example.com"));
    assert!(!domain_matches("", ".example.com"));
}

#[test]
fn hint_domains_must_name_one_site() {
    for ok in [
        ".example.com",
        "example.com",
        "music.example.co.uk",
        "example.io",
        "x.uk",
    ] {
        assert!(is_scoped_cookie_domain(ok), "{ok}");
    }
    for broad in [
        "",
        ".",
        "com",
        ".com",
        "co.uk",
        ".co.uk",
        "com.au",
        "or.jp",
        "example..com",
    ] {
        assert!(!is_scoped_cookie_domain(broad), "{broad}");
    }
    assert!(!domain_matches(".example.com", ".com"));
    assert!(!domain_matches("login.example.co.uk", "co.uk"));
}

#[test]
fn a_suffix_hint_captures_nothing() {
    let mut h = hint(CaptureKind::CookieHeader, &["sid"]);
    h.cookie_domain = ".com".to_owned();
    let jar = [cookie("sid", "s3cret", ".example.com")];
    assert_eq!(plain(evaluate_cookies(&h, &jar)), None);
    let got = capture_session(
        &h,
        &AtomicBool::new(false),
        Instant::now() + Duration::from_secs(5),
    );
    assert!(matches!(got, Err(CaptureError::BroadCookieDomain)));
}

#[test]
fn cookie_value_waits_for_a_named_non_empty_cookie() {
    let h = hint(CaptureKind::CookieValue, &["sid", "sid2"]);
    let before = [
        cookie("track", "1", ".example.com"),
        cookie("sid", "", ".example.com"),
    ];
    assert_eq!(plain(evaluate_cookies(&h, &before)), None);
    let after = [
        cookie("sid", "s3cret", "login.example.com"),
        cookie("sid", "x", ".other.com"),
    ];
    assert_eq!(
        plain(evaluate_cookies(&h, &after)).as_deref(),
        Some("s3cret")
    );

    let both = [
        cookie("sid2", "second", ".example.com"),
        cookie("sid", "first", ".example.com"),
    ];
    assert_eq!(
        plain(evaluate_cookies(&h, &both)).as_deref(),
        Some("first"),
        "bare value of the first name in hint order, not a joined header"
    );
}

#[test]
fn cookie_header_needs_every_named_cookie_and_joins_scope() {
    let h = hint(CaptureKind::CookieHeader, &["a", "b"]);
    let partial = [cookie("a", "1", ".example.com")];
    assert_eq!(plain(evaluate_cookies(&h, &partial)), None);
    let full = [
        cookie("a", "1", ".example.com"),
        cookie("z", "9", "www.example.com"),
        cookie("b", "2", ".example.com"),
        cookie("q", "0", ".elsewhere.net"),
    ];
    assert_eq!(
        plain(evaluate_cookies(&h, &full)).as_deref(),
        Some("a=1; z=9; b=2")
    );
}

#[test]
fn network_header_matches_prefix_and_name_case_insensitively() {
    let h = hint(CaptureKind::NetworkHeader, &[]);
    let headers = json!({"authorization": " OAuth tok ", "Accept": "*/*"});
    let map = headers.as_object().unwrap();
    assert_eq!(
        plain(match_header(&h, "https://api.example.com/v1/me", map)).as_deref(),
        Some("OAuth tok")
    );
    assert_eq!(
        plain(match_header(&h, "https://cdn.example.com/x", map)),
        None
    );
}

#[test]
fn devtools_cookie_result_parses() {
    let v = json!({"cookies": [{"name": "sid", "value": "v", "domain": ".example.com", "path": "/"}, {"bad": 1}]});
    assert_eq!(parse_cookies(&v), vec![cookie("sid", "v", ".example.com")]);
}

#[test]
fn cookie_debug_hides_the_value() {
    let shown = format!("{:?}", cookie("sid", "s3cret", ".example.com"));
    assert!(shown.contains("sid"));
    assert!(!shown.contains("s3cret"));
}

#[test]
fn login_url_must_be_plain_https() {
    assert!(is_safe_login_url("https://login.example.com/a?b=c"));
    for bad in [
        "http://login.example.com/",
        "https://user:pw@login.example.com/",
        "https://user@login.example.com/",
        "https://login.example.com/ --remote-allow-origins=*",
        "https://login.example.com/\n",
        "https://login.example.com/\t",
        "https://login.example.com/\u{7f}",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://",
        "",
    ] {
        assert!(!is_safe_login_url(bad), "{bad:?}");
    }
}
