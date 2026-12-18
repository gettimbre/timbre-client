use super::*;

const SECRET: &str = "S3cr3tValue9xQ";
const ALLOWED_SERVER_KEYS: &[&str] = &[
    "kind",
    "app",
    "app_version",
    "server_version",
    "os",
    "os_version",
    "arch",
    "mode",
    "error_code",
    "error_reason",
    "provider",
    "message",
    "stack",
    "context",
    "recent_logs",
    "client_timestamp_ms",
];

fn summary() -> Summary {
    Summary {
        client_version: "0.1.7".to_owned(),
        os: "Windows 11".to_owned(),
        screen: "search".to_owned(),
        at: 1_766_000_000,
        log_tail: vec![
            format!("http X-Timbre-Key: {SECRET}"),
            format!("GET https://cdn/x?sig={SECRET}"),
        ],
    }
}

fn assert_matches_server_contract(json: &str) -> serde_json::Map<String, Value> {
    assert!(json.len() <= MAX_BODY_BYTES, "body exceeds 64 KiB");
    let map = serde_json::from_str::<Value>(json)
        .expect("valid json")
        .as_object()
        .expect("json object")
        .clone();
    for key in map.keys() {
        assert!(
            ALLOWED_SERVER_KEYS.contains(&key.as_str()),
            "unexpected wire key `{key}` in {json}"
        );
    }
    let app_ver = map["app_version"].as_str().expect("app_version");
    assert!(!app_ver.is_empty() && app_ver.len() <= MAX_SHORT_LABEL_BYTES);
    let os = map["os"].as_str().expect("os");
    assert!(!os.is_empty() && os.len() <= MAX_OS_BYTES);
    map
}

#[test]
fn a_crash_report_carries_context_and_no_secret() {
    let report = ProblemReport::crash(
        &summary(),
        &format!("bad Authorization: Bearer {SECRET}"),
        r"C:\Users\Aryn\src\app.rs:10:5",
        &format!("0: main\n at /home/aryn/x.rs\n Cookie: media-user-token={SECRET}"),
        &Redactor::default(),
    );
    let json = report.to_json();
    for leaked in [SECRET, "Aryn", "aryn"] {
        assert!(!json.contains(leaked), "{leaked} in {json}");
    }
    let map = assert_matches_server_contract(&json);
    assert_eq!(map["kind"].as_str(), Some("crash"));
    assert_eq!(map["app_version"].as_str(), Some("0.1.7"));
    assert_eq!(map["os_version"].as_str(), Some("Windows 11"));
    assert_eq!(map["client_timestamp_ms"].as_u64(), Some(1_766_000_000_000));
    assert_eq!(map["context"]["screen"].as_str(), Some("search"));
    assert!(
        map["context"]["location"]
            .as_str()
            .is_some_and(|s| s.contains("app.rs:10:5"))
    );
    assert!(map["stack"].as_str().is_some());
    assert_eq!(ProblemReport::from_json(&json), Some(report));
}

#[test]
fn a_playback_report_matches_server_schema_and_keeps_incident_facts() {
    let incident = PlaybackIncident {
        track_id: "pr~soundcloud~1".to_owned(),
        provider: "soundcloud".to_owned(),
        codec: "AAC 160".to_owned(),
        position_ms: 162_000,
        duration_ms: 401_000,
        http_status: Some(502),
        code: "audio_dsp.source_io".to_owned(),
        server_code: Some(timbre_client_kernel::server_code::PROVIDERS_UPSTREAM_ERROR.to_owned()),
        message: format!("token={SECRET}"),
        retries: 2,
    };
    let report = ProblemReport::playback(&summary(), &incident, &Redactor::default());
    let json = report.to_json();
    assert!(!json.contains(SECRET), "{json}");
    let map = assert_matches_server_contract(&json);
    assert_eq!(map["kind"].as_str(), Some("playback_error"));
    assert_eq!(map["provider"].as_str(), Some("soundcloud"));
    assert_eq!(map["error_code"].as_str(), Some("audio_dsp.source_io"));
    assert_eq!(map["context"]["track_id"].as_str(), Some("pr~soundcloud~1"));
    assert_eq!(map["context"]["codec"].as_str(), Some("AAC 160"));
    assert_eq!(map["context"]["position_ms"].as_str(), Some("162000"));
    assert_eq!(map["context"]["http_status"].as_str(), Some("502"));
    assert_eq!(
        report.identity(),
        ["playback_error", "audio_dsp.source_io", "", "soundcloud"]
    );
}

#[test]
fn oversized_logs_and_stack_stay_within_server_limits() {
    let mut s = summary();
    s.os = "Linux Fedora Very Long Distribution Name That Exceeds 64 Bytes Easily\n\t".to_owned();
    s.log_tail = (0..120)
        .map(|i| format!("{i}: {}", "x".repeat(1_500)))
        .collect();
    let report = ProblemReport::crash(
        &s,
        &"m".repeat(3_000),
        "app.rs:1",
        &"s".repeat(40_000),
        &Redactor::default(),
    );
    let json = report.to_json();
    let map = assert_matches_server_contract(&json);
    let os_ver = map["os_version"].as_str().expect("os_version");
    assert!(os_ver.len() <= MAX_SHORT_LABEL_BYTES && !os_ver.chars().any(char::is_control));
    assert!(map["message"].as_str().expect("msg").len() <= MAX_MESSAGE_BYTES);
    assert!(map["stack"].as_str().expect("stack").len() <= MAX_STACK_BYTES);
    if let Some(logs) = map.get("recent_logs").and_then(Value::as_array) {
        assert!(logs.len() <= MAX_LOG_LINES);
        for line in logs {
            assert!(line.as_str().expect("line").len() <= MAX_LOG_LINE_BYTES);
        }
    }
}

#[test]
fn server_json_is_redacted_by_key_and_by_content() {
    let raw = format!(
        r#"{{"version":"0.1.6","linked":true,"token_present":true,
           "plugins":[{{"id":"apple","cookies":{{"a":"{SECRET}"}},"log":"GET /x?t={SECRET}"}}]}}"#
    );
    let out = redact_json(&raw, &Redactor::default());
    assert!(!out.contains(SECRET), "{out}");
    assert!(out.contains("0.1.6") && out.contains("\"token_present\": true"));
    assert!(!redact_json(&format!("password={SECRET}"), &Redactor::default()).contains(SECRET));
}

#[test]
fn long_text_is_cut_on_a_character_boundary_within_budget() {
    assert_eq!(clip("\u{436}\u{436}", 3), "\u{436}");
    assert_eq!(
        clip("\u{436}\u{436}\u{436}\u{436}\u{436}", 9),
        "\u{436} [cut]"
    );
}
