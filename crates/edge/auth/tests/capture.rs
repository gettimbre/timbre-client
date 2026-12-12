//! Cookie and header capture matching for browser-session hints.

use serde_json::json;
use timbre_client_kernel::{BrowserSessionHint, CaptureKind};
use timbre_edge_auth::{Cookie, domain_matches, evaluate_cookies, match_header, parse_cookies};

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
fn cookie_value_waits_for_a_named_non_empty_cookie() {
    let h = hint(CaptureKind::CookieValue, &["sid", "sid2"]);
    let before = [
        cookie("track", "1", ".example.com"),
        cookie("sid", "", ".example.com"),
    ];
    assert_eq!(evaluate_cookies(&h, &before), None);
    let after = [
        cookie("sid", "s3cret", "login.example.com"),
        cookie("sid", "x", ".other.com"),
    ];
    assert_eq!(evaluate_cookies(&h, &after).as_deref(), Some("s3cret"));
}

#[test]
fn cookie_header_needs_every_named_cookie_and_joins_scope() {
    let h = hint(CaptureKind::CookieHeader, &["a", "b"]);
    let partial = [cookie("a", "1", ".example.com")];
    assert_eq!(evaluate_cookies(&h, &partial), None);
    let full = [
        cookie("a", "1", ".example.com"),
        cookie("z", "9", "www.example.com"),
        cookie("b", "2", ".example.com"),
        cookie("q", "0", ".elsewhere.net"),
    ];
    assert_eq!(
        evaluate_cookies(&h, &full).as_deref(),
        Some("a=1; z=9; b=2")
    );
}

#[test]
fn network_header_matches_prefix_and_name_case_insensitively() {
    let h = hint(CaptureKind::NetworkHeader, &[]);
    let headers = json!({"authorization": " OAuth tok ", "Accept": "*/*"});
    let map = headers.as_object().unwrap();
    assert_eq!(
        match_header(&h, "https://api.example.com/v1/me", map).as_deref(),
        Some("OAuth tok")
    );
    assert_eq!(match_header(&h, "https://cdn.example.com/x", map), None);
}

#[test]
fn devtools_cookie_result_parses() {
    let v = json!({"cookies": [{"name": "sid", "value": "v", "domain": ".example.com", "path": "/"}, {"bad": 1}]});
    assert_eq!(parse_cookies(&v), vec![cookie("sid", "v", ".example.com")]);
}
