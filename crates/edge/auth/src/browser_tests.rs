//! Capture against a scripted `DevTools` endpoint whose launcher process has
//! already exited, as `msedge.exe` does when it hands the window over.

use crate::browser::{CaptureError, capture_from};
use crate::launch::Session;
use crate::ws::tests::{frame, read_client_frame};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use timbre_client_kernel::{BrowserSessionHint, CaptureKind, Secret};

static NEXT_PROFILE: AtomicU32 = AtomicU32::new(0);

fn apple_hint() -> BrowserSessionHint {
    BrowserSessionHint {
        login_url: "https://music.apple.com/us/login".to_owned(),
        capture_kind: CaptureKind::CookieValue,
        cookie_names: vec!["media-user-token".to_owned()],
        cookie_domain: "music.apple.com".to_owned(),
        header_name: None,
        url_prefix: None,
        allow_embedded_webview: true,
        instructions: String::new(),
    }
}

fn cookie(name: &str, value: &str) -> Value {
    json!({"name": name, "value": value, "domain": ".music.apple.com", "httpOnly": true})
}

fn accept(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().unwrap();
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    stream
        .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
        .unwrap();
    stream
}

/// Answer each cookie poll with the next entry of `cookies` and each page poll
/// with the next entry of `pages`; returns whether `Browser.close` came.
fn run(
    cookies: Vec<Value>,
    pages: Vec<bool>,
) -> (Result<Secret<String>, CaptureError>, JoinHandle<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        let (mut cookies, mut pages) = (cookies.into_iter(), pages.into_iter());
        loop {
            let (_, body) = read_client_frame(&mut stream);
            let msg: Value = serde_json::from_slice(&body).unwrap();
            let result = match msg["method"].as_str().unwrap() {
                "Storage.getCookies" => {
                    json!({"cookies": cookies.next().unwrap_or_else(|| json!([]))})
                }
                "Target.getTargets" if pages.next().unwrap_or(true) => {
                    json!({"targetInfos": [{"type": "page"}]})
                }
                "Target.getTargets" => json!({"targetInfos": [{"type": "service_worker"}]}),
                "Browser.close" => return true,
                _ => json!({}),
            };
            let reply = json!({"id": msg["id"], "result": result}).to_string();
            stream
                .write_all(&frame(true, 0x1, reply.as_bytes()))
                .unwrap();
        }
    });
    let profile = std::env::temp_dir().join(format!(
        "timbre-login-test-{}-{}",
        std::process::id(),
        NEXT_PROFILE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&profile).unwrap();
    std::fs::write(
        profile.join("DevToolsActivePort"),
        format!("{port}\n/devtools/browser/x\n"),
    )
    .unwrap();
    let mut child = Command::new("true").spawn().unwrap();
    child.wait().unwrap();
    let session = Session { child, profile };
    let deadline = Instant::now() + Duration::from_secs(10);
    let got = capture_from(&session, &apple_hint(), &AtomicBool::new(false), deadline);
    (got, server)
}

#[test]
fn an_exited_launcher_does_not_end_the_sign_in() {
    let (got, server) = run(
        vec![
            json!([]),
            json!([cookie("geo", "US"), cookie("media-user-token", "tok")]),
        ],
        vec![],
    );
    assert_eq!(got.ok().map(Secret::into_inner).as_deref(), Some("tok"));
    assert!(server.join().unwrap(), "the window is asked to close");
}

#[test]
fn the_older_cookie_name_is_accepted() {
    let (got, _server) = run(vec![json!([cookie("music-user-token", "old")])], vec![]);
    assert_eq!(got.ok().map(Secret::into_inner).as_deref(), Some("old"));
}

#[test]
fn closing_the_last_page_ends_the_sign_in() {
    let (got, _server) = run(vec![], vec![true, false]);
    assert!(matches!(got, Err(CaptureError::Closed)), "{got:?}");
}
