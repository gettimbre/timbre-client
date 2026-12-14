//! Release lookup: allowlist on every redirect hop, redirect cap, `ETag`
//! revalidation, the `releases/latest` fallback, and the bare request shape.

mod common;

use common::{FakeTransport, redirect, response};
use timbre_edge_update::{CheckSource, UpdateCache, check_latest, failures};

const API: &str = "https://api.github.com/repos/gettimbre/timbre-client/releases/latest";
const PAGE: &str = "https://github.com/gettimbre/timbre-client/releases/latest";

fn release_json(tag: &str) -> Vec<u8> {
    format!(r#"{{"tag_name":"{tag}","html_url":"https://evil.test/x","assets":[]}}"#).into_bytes()
}

#[test]
fn fresh_answer_is_cached_with_its_etag_and_a_locally_built_url() {
    let t = FakeTransport::default();
    t.route(
        "GET",
        API,
        response(200, &[("etag", "W/\"v1\"")], &release_json("v0.1.4")),
    );
    let mut cache = UpdateCache::default();
    let latest = check_latest(&t, &mut cache, 100).unwrap();
    assert_eq!(latest.version.to_string(), "0.1.4");
    assert_eq!(latest.source, CheckSource::Api);
    assert_eq!(
        latest.release_url,
        "https://github.com/gettimbre/timbre-client/releases/tag/v0.1.4"
    );
    assert_eq!(cache.etag.as_deref(), Some("W/\"v1\""));
    assert_eq!(cache.checked_at, 100);
    assert_eq!(cache.latest_version.as_deref(), Some("0.1.4"));
}

#[test]
fn not_modified_reuses_the_cache_and_sends_if_none_match() {
    let t = FakeTransport::default();
    t.route("GET", API, response(304, &[], b""));
    let mut cache = UpdateCache {
        etag: Some("W/\"v1\"".to_owned()),
        latest_version: Some("0.1.4".to_owned()),
        checked_at: 5,
        ..UpdateCache::default()
    };
    let latest = check_latest(&t, &mut cache, 200).unwrap();
    assert_eq!(latest.source, CheckSource::NotModified);
    assert_eq!(latest.version.to_string(), "0.1.4");
    assert_eq!(cache.checked_at, 200);
    let sent = t.sent.lock().unwrap();
    assert!(
        sent[0]
            .headers
            .iter()
            .any(|(k, v)| k == "If-None-Match" && v == "W/\"v1\"")
    );
}

#[test]
fn request_carries_nothing_but_a_fixed_user_agent_and_accept() {
    let t = FakeTransport::default();
    t.route("GET", API, response(200, &[], &release_json("v0.1.4")));
    check_latest(&t, &mut UpdateCache::default(), 1).unwrap();
    let sent = t.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].url, API);
    let names: Vec<&str> = sent[0].headers.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["User-Agent", "Accept"]);
    assert_eq!(
        sent[0].headers[0].1,
        format!("timbre-desktop/{}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn rate_limited_api_falls_back_to_the_latest_redirect_and_drops_the_etag() {
    let t = FakeTransport::default();
    t.route("GET", API, response(403, &[], b"rate limited"));
    t.route(
        "HEAD",
        PAGE,
        redirect("https://github.com/gettimbre/timbre-client/releases/tag/v0.2.0"),
    );
    let mut cache = UpdateCache {
        etag: Some("W/\"old\"".to_owned()),
        latest_version: Some("0.1.4".to_owned()),
        ..UpdateCache::default()
    };
    let latest = check_latest(&t, &mut cache, 9).unwrap();
    assert_eq!(latest.source, CheckSource::Redirect);
    assert_eq!(latest.version.to_string(), "0.2.0");
    assert_eq!(cache.etag, None);
}

#[test]
fn fallback_redirect_into_another_repository_is_refused() {
    let t = FakeTransport::default();
    t.route("GET", API, response(500, &[], b""));
    t.route(
        "HEAD",
        PAGE,
        redirect("https://github.com/someone/timbre-client/releases/tag/v9.0.0"),
    );
    let err = check_latest(&t, &mut UpdateCache::default(), 1).unwrap_err();
    assert_eq!(err.code, failures::URL_REFUSED);
}

#[test]
fn every_redirect_hop_is_checked_before_it_is_sent() {
    for target in [
        "https://evil.test/latest",
        "http://api.github.com/repos/gettimbre/timbre-client/releases/latest",
        "https://api.github.com:444/x",
        "//evil.test/x",
    ] {
        let t = FakeTransport::default();
        t.route("GET", API, redirect(target));
        t.route("HEAD", PAGE, redirect(target));
        let err = check_latest(&t, &mut UpdateCache::default(), 1).unwrap_err();
        assert_eq!(err.code, failures::URL_REFUSED, "{target}");
        assert!(
            t.urls().iter().all(|u| u == API || u == PAGE),
            "{target}: {:?}",
            t.urls()
        );
    }
}

#[test]
fn redirect_chains_stop_after_five_hops() {
    let hop = |n: usize| format!("https://api.github.com/hop/{n}");
    let build = |hops: usize| {
        let t = FakeTransport::default();
        t.route("GET", API, redirect(&hop(1)));
        for n in 1..hops {
            t.route("GET", &hop(n), redirect(&hop(n + 1)));
        }
        t.route(
            "GET",
            &hop(hops),
            response(200, &[], &release_json("v0.1.9")),
        );
        t
    };
    let five = build(5);
    assert!(check_latest(&five, &mut UpdateCache::default(), 1).is_ok());
    let six = build(6);
    let err = check_latest(&six, &mut UpdateCache::default(), 1).unwrap_err();
    assert_eq!(err.code, failures::URL_REFUSED);
    assert!(!six.urls().contains(&hop(6)));
}

#[test]
fn garbage_tags_are_not_cached() {
    let t = FakeTransport::default();
    t.route(
        "GET",
        API,
        response(200, &[], &release_json("latest; rm -rf /")),
    );
    let mut cache = UpdateCache::default();
    assert!(check_latest(&t, &mut cache, 1).is_err());
    assert_eq!(cache.latest_version, None);
}
