//! Loopback OAuth listener: happy path, stray requests, provider denial,
//! unrelated paths, and cancel.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use timbre_client_kernel::Secret;
use timbre_edge_auth::{CallbackError, LoopbackListener, evaluate_callback, query_for_path};

fn hit(port: u16, target: &str) -> String {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else {
        unreachable!("listener accepts loopback connections");
    };
    let _ = write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn wait_in_thread(
    listener: LoopbackListener,
    state: &'static str,
    cancel: Arc<AtomicBool>,
) -> thread::JoinHandle<Result<String, CallbackError>> {
    thread::spawn(move || {
        listener
            .wait_for_code(state, &cancel, Instant::now() + Duration::from_secs(10))
            .map(Secret::into_inner)
    })
}

#[test]
fn happy_path_returns_code_and_answers_a_closing_page() {
    let listener = LoopbackListener::bind(0, "callback", false).unwrap();
    let port = listener.port();
    assert_eq!(
        listener.redirect_uri(),
        format!("http://127.0.0.1:{port}/callback")
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let waiter = wait_in_thread(listener, "st-1", cancel);
    let favicon = hit(port, "/favicon.ico");
    assert!(favicon.starts_with("HTTP/1.1 404"));
    let page = hit(port, "/callback?code=a%2Bb&state=st-1");
    assert!(page.starts_with("HTTP/1.1 200"));
    assert!(page.contains("Connected to Timbre"));
    assert_eq!(waiter.join().unwrap(), Ok("a+b".to_owned()));
}

#[test]
fn stray_requests_are_refused_without_ending_the_wait() {
    let listener = LoopbackListener::bind(0, "/cb", false).unwrap();
    let port = listener.port();
    let waiter = wait_in_thread(listener, "good", Arc::new(AtomicBool::new(false)));
    for stray in [
        "/cb?code=x&state=evil",
        "/cb?error=access_denied",
        "/cb?error=access_denied&state=evil",
    ] {
        let page = hit(port, stray);
        assert!(page.starts_with("HTTP/1.1 400"), "{stray}: {page}");
        assert!(!waiter.is_finished(), "{stray} ended the wait");
    }
    let page = hit(port, "/cb?code=real&state=good");
    assert!(page.starts_with("HTTP/1.1 200"));
    assert_eq!(waiter.join().unwrap(), Ok("real".to_owned()));
}

#[test]
fn a_denial_with_the_right_state_ends_the_wait() {
    let listener = LoopbackListener::bind(0, "/cb", false).unwrap();
    let port = listener.port();
    let waiter = wait_in_thread(listener, "good", Arc::new(AtomicBool::new(false)));
    let page = hit(port, "/cb?error=access_denied&state=good");
    assert!(page.starts_with("HTTP/1.1 400"));
    assert_eq!(
        waiter.join().unwrap(),
        Err(CallbackError::Denied("access_denied".to_owned()))
    );
}

#[test]
fn cancel_stops_the_wait_promptly() {
    let listener = LoopbackListener::bind(0, "/cb", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let waiter = wait_in_thread(listener, "s", Arc::clone(&cancel));
    thread::sleep(Duration::from_millis(150));
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(waiter.join().unwrap(), Err(CallbackError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn taken_port_falls_back_only_when_allowed() {
    let first = LoopbackListener::bind(0, "/cb", false).unwrap();
    let port = first.port();
    assert!(LoopbackListener::bind(port, "/cb", false).is_err());
    let second = LoopbackListener::bind(port, "/cb", true).unwrap();
    assert_ne!(second.port(), port);
}

#[test]
fn denial_and_missing_code_are_named() {
    let q = query_for_path(
        "/cb?error=access_denied&error_description=User%20said%20no&state=s",
        "/cb",
    )
    .unwrap();
    assert_eq!(
        evaluate_callback(&q, "s").map(Secret::into_inner),
        Err(CallbackError::Denied("User said no".to_owned()))
    );
    for target in ["/cb?error=access_denied", "/cb?error=access_denied&state=x"] {
        let q = query_for_path(target, "/cb").unwrap();
        assert_eq!(
            evaluate_callback(&q, "s").map(Secret::into_inner),
            Err(CallbackError::StateMismatch),
            "{target}"
        );
    }
    let q = query_for_path("/cb?state=s", "/cb").unwrap();
    assert_eq!(
        evaluate_callback(&q, "s").map(Secret::into_inner),
        Err(CallbackError::MissingCode)
    );
    assert!(query_for_path("/other?code=1", "/cb").is_none());
}

#[test]
fn raw_errors_stay_out_of_user_text() {
    let io = CallbackError::Io("os error 10048 at 127.0.0.1:53682".to_owned());
    assert!(!io.to_string().contains("10048"));
    let cap = timbre_edge_auth::CaptureError::Protocol("ws://127.0.0.1:9222/x".to_owned());
    assert!(!cap.to_string().contains("9222"));
}
