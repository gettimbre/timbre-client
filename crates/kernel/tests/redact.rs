//! Nothing secret or personal may survive redaction of logs and reports.

use timbre_client_kernel::redact::{Redactor, is_sensitive_key, redact_text};

const SECRET: &str = "S3cr3tValue9xQ";

#[track_caller]
fn assert_clean(input: &str) {
    let out = redact_text(input);
    assert!(!out.contains(SECRET), "leaked from {input:?}: {out:?}");
    assert_eq!(redact_text(&out), out, "not idempotent for {input:?}");
}

#[test]
fn every_secret_header_is_removed_in_every_spelling() {
    for key in [
        "X-Timbre-Key",
        "Authorization",
        "Cookie",
        "Set-Cookie",
        "media-user-token",
        "music-user-token",
        "password",
        "access_token",
        "client_secret",
        "api_key",
        "sessionId",
    ] {
        assert!(is_sensitive_key(key), "{key}");
        let lower = key.to_ascii_lowercase();
        for text in [
            format!("{key}: {SECRET}"),
            format!("{lower}: {SECRET}\nnext line"),
            format!("{key}={SECRET}"),
            format!("{key}={SECRET}; Path=/"),
            format!("\"{key}\": \"{SECRET}\""),
            format!("\\\"{key}\\\":\\\"{SECRET}\\\""),
            format!("'{key}': '{SECRET}'"),
            format!("{key}=Str(\"{SECRET}\") other=Int(1)"),
            format!("{key}=Some(\"{SECRET}\")"),
            format!("\"{key}\":[\"{SECRET}\"]"),
            format!("{:?}", format!("{key}: {SECRET}")),
        ] {
            assert_clean(&text);
        }
    }
}

#[test]
fn header_lists_schemes_and_multi_part_cookies_are_removed() {
    for text in [
        format!("(\"X-Timbre-Key\", \"{SECRET}\")"),
        format!("Authorization: Bearer {SECRET}"),
        format!("sent Bearer {SECRET} upstream"),
        format!("Cookie: a=1; media-user-token={SECRET}; b=2"),
        format!("Cookie: a=\"1\"; b={SECRET}"),
        format!("{{\"cookie\":\"a=1; b={SECRET}\"}}"),
        format!("media-user-token {SECRET}"),
        format!("password: two words {SECRET}"),
        format!("--token={SECRET}"),
    ] {
        assert_clean(&text);
    }
}

#[test]
fn urls_lose_their_query_fragment_and_user_info() {
    for text in [
        format!("GET https://cdn.example/a.mp3?sig={SECRET}&e=1 failed"),
        format!("GET https://cdn.example/a.mp3?Expires=1&X-Amz={SECRET}"),
        format!("/api/v1/stream/t1?t={SECRET}"),
        format!("https://me:{SECRET}@host/x"),
        format!("http://127.0.0.1:9/cb#state={SECRET}"),
    ] {
        assert_clean(&text);
    }
    assert_eq!(
        redact_text("GET https://cdn.example/a.mp3?e=1 failed"),
        "GET https://cdn.example/a.mp3?[redacted] failed"
    );
}

#[test]
fn unlabelled_device_keys_and_jwts_are_removed() {
    for text in [
        "key was abcd1234efgh_0123456789abcdef0123456789abcdef",
        "tbk_0123456789abcdef",
        "eyJhbGciOiJIUzI1NiIsInR5cCI6.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2lnbmF0dXJl",
    ] {
        let out = redact_text(text);
        for part in ["0123456789abcdef", "eyJ", "c2lnbmF0dXJl"] {
            assert!(!out.contains(part), "{out}");
        }
    }
}

#[test]
fn home_paths_lose_the_user_name_on_every_platform() {
    for (text, want) in [
        ("/home/aryn/.local/share", "/home/[user]/.local/share"),
        ("/Users/aryn/Library/x", "/Users/[user]/Library/x"),
        (
            r"C:\Users\Aryn Yklas\AppData\Local",
            r"C:\Users\[user]\AppData\Local",
        ),
        (
            r"C:\\Users\\Aryn Yklas\\AppData",
            r"C:\\Users\\[user]\\AppData",
        ),
        ("C:/Users/Aryn Yklas/AppData", "C:/Users/[user]/AppData"),
        (r"c:\users\aryn", r"c:\users\[user]"),
        ("file:///home/aryn/a.rs:12", "file:///home/[user]/a.rs:12"),
    ] {
        assert_eq!(redact_text(text), want);
    }
    let custom = Redactor::new([r"D:\Profiles\aryn".to_owned(), "/".to_owned()]);
    assert_eq!(
        custom.apply(r#"dir="D:\\Profiles\\aryn\\Timbre" and D:\Profiles\aryn\x"#),
        r#"dir="[home]\\Timbre" and [home]\x"#
    );
}

#[test]
fn emails_are_removed() {
    assert_eq!(
        redact_text("linked as aryn.y@example.com now"),
        "linked as [email] now"
    );
}

#[test]
fn playback_diagnostics_stay_readable() {
    let line = "1766000000 [Error] ui.playback_error track_id=Str(\"pr~soundcloud~123\") \
                provider=Str(\"soundcloud\") codec=Str(\"AAC 160\") position_ms=Int(162000) \
                http_status=Int(502) track_key=Int(7) code=Str(\"audio_dsp.decode_failed\")";
    assert_eq!(redact_text(line), line);
    let unicode = "\u{410}\u{440}\u{44b}\u{43d}: \u{43f}\u{443}\u{442}\u{44c} /x";
    assert_eq!(redact_text(unicode), unicode);
}
