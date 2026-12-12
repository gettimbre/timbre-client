//! Link extraction and validation for server-provided setup text.

use timbre_client_core::auth_flows::{TextSpan, is_safe_link, link_label, split_links};

#[test]
fn splits_links_out_of_prose() {
    let spans = split_links("Create an app at https://dev.example.com/apps, then copy the key.");
    assert_eq!(
        spans,
        vec![
            TextSpan::Text("Create an app at "),
            TextSpan::Link("https://dev.example.com/apps"),
            TextSpan::Text(", then copy the key."),
        ]
    );
}

#[test]
fn keeps_query_ampersands_and_balanced_parens() {
    let url = "https://auth.example.com/authorize?client_id=a&state=b&scope=x%20y";
    assert_eq!(split_links(url), vec![TextSpan::Link(url)]);
    let spans = split_links("(see https://en.example.org/wiki/Foo_(bar)).");
    assert_eq!(
        spans,
        vec![
            TextSpan::Text("(see "),
            TextSpan::Link("https://en.example.org/wiki/Foo_(bar)"),
            TextSpan::Text(")."),
        ]
    );
}

#[test]
fn several_links_and_mixed_case_scheme() {
    let spans = split_links("HTTPS://a.example.com and http://127.0.0.1:43821/cb");
    assert_eq!(
        spans,
        vec![
            TextSpan::Link("HTTPS://a.example.com"),
            TextSpan::Text(" and "),
            TextSpan::Link("http://127.0.0.1:43821/cb"),
        ]
    );
}

#[test]
fn unsafe_candidates_stay_text() {
    for text in [
        "javascript:alert(1)",
        "https://",
        "https://user:pw@evil.example.com/",
        "https://.example.com",
        "file:///C:/Windows",
        "httpx://example.com",
    ] {
        assert!(
            split_links(text)
                .iter()
                .all(|s| matches!(s, TextSpan::Text(_))),
            "{text}"
        );
    }
    assert_eq!(split_links(""), Vec::new());
}

#[test]
fn validates_links_for_the_opener() {
    assert!(is_safe_link("https://example.com"));
    assert!(is_safe_link("https://example.com:8443/a?b=c&d=e#f"));
    assert!(is_safe_link("http://[::1]:43821/callback"));
    assert!(!is_safe_link("https://exa mple.com"));
    assert!(!is_safe_link("https://example.com/\u{7}"));
    assert!(!is_safe_link("ftp://example.com"));
    assert!(!is_safe_link(&format!(
        "https://e.com/{}",
        "a".repeat(3000)
    )));
}

#[test]
fn labels_are_short_and_scheme_free() {
    assert_eq!(link_label("https://example.com/", 40), "example.com");
    assert_eq!(
        link_label("https://example.com/a/very/long/path", 16),
        "example.com/a..."
    );
}

#[test]
fn trailing_punctuation_and_wrapping_stay_outside_the_link() {
    let cases = [
        (
            "Get a key at https://dev.example.com/keys.",
            "https://dev.example.com/keys",
        ),
        (
            "(https://dev.example.com/keys)",
            "https://dev.example.com/keys",
        ),
        (
            "[https://dev.example.com/keys]",
            "https://dev.example.com/keys",
        ),
        (
            "see https://dev.example.com/keys...",
            "https://dev.example.com/keys",
        ),
        (
            "open https://dev.example.com/a?b=c&d=e!",
            "https://dev.example.com/a?b=c&d=e",
        ),
        (
            "\"https://dev.example.com/keys\"",
            "https://dev.example.com/keys",
        ),
        (
            "<https://dev.example.com/keys>",
            "https://dev.example.com/keys",
        ),
        (
            "'https://dev.example.com/keys'",
            "https://dev.example.com/keys",
        ),
        (
            "https://dev.example.com/keys;",
            "https://dev.example.com/keys",
        ),
    ];
    for (text, want) in cases {
        let links: Vec<&str> = split_links(text)
            .into_iter()
            .filter_map(|s| match s {
                TextSpan::Link(l) => Some(l),
                TextSpan::Text(_) => None,
            })
            .collect();
        assert_eq!(links, vec![want], "{text}");
    }
}
