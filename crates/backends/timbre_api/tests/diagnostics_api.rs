//! Diagnostics bundle and report routes: present, missing, and failing.

mod provider_mock;

use http::StatusCode;
use provider_mock::{Route, empty, find, json, not_found, recorded, serve};

type Answer = http::Response<http_body_util::Full<bytes::Bytes>>;

fn present(method: &str, path: &str) -> Answer {
    match (method, path) {
        ("GET", "/api/v1/diagnostics/bundle") => json(StatusCode::OK, r#"{"v":1}"#.to_owned()),
        ("POST", "/api/v1/diagnostics/reports") => json(
            StatusCode::CREATED,
            r#"{"accepted":true,"report_id":"rpt-1"}"#.to_owned(),
        ),
        _ => not_found(),
    }
}

fn old_server(_: &str, _: &str) -> Answer {
    not_found()
}

fn forbidden(_: &str, _: &str) -> Answer {
    empty(StatusCode::FORBIDDEN, &[])
}

fn broken(_: &str, _: &str) -> Answer {
    json(
        StatusCode::INTERNAL_SERVER_ERROR,
        r#"{"error":{"code":"api.internal","message":"boom"}}"#.to_owned(),
    )
}

#[test]
fn bundle_and_report_reach_a_server_that_has_the_routes() {
    let (backend, log) = serve(present);
    assert_eq!(
        backend.diagnostics_bundle().unwrap().as_deref(),
        Some(r#"{"v":1}"#)
    );
    assert!(
        backend
            .submit_diagnostics_report(r#"{"kind":"crash"}"#.to_owned())
            .unwrap()
    );
    let sent = find(&log, "POST", "/api/v1/diagnostics/reports").unwrap();
    assert_eq!(sent.body, r#"{"kind":"crash"}"#);
    assert_eq!(sent.content_type.as_deref(), Some("application/json"));
    assert_eq!(recorded(&log).len(), 2);
}

#[test]
fn an_old_server_is_reported_as_missing_and_other_failures_surface() {
    let (old, _log) = serve(old_server);
    assert_eq!(old.diagnostics_bundle().unwrap(), None);
    assert!(!old.submit_diagnostics_report("{}".to_owned()).unwrap());
    let (denied, _log) = serve(forbidden as Route);
    assert_eq!(denied.diagnostics_bundle().unwrap(), None);
    assert!(!denied.submit_diagnostics_report("{}".to_owned()).unwrap());
    let (bad, _log) = serve(broken as Route);
    assert!(bad.diagnostics_bundle().is_err());
    assert!(bad.submit_diagnostics_report("{}".to_owned()).is_err());
}
