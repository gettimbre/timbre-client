//! Browser-session capture: the provider login page opens in a Chromium-family
//! app window (Edge, the `WebView2` engine, on Windows) with a throwaway
//! profile, and the declared cookie or request header is read over the
//! loopback `DevTools` endpoint. A separate process keeps the UI event loop and
//! the build free of an embedded webview.

use crate::capture::{
    evaluate_cookies, is_safe_login_url, is_scoped_cookie_domain, match_header, parse_cookies,
    scoped_cookie_header,
};
use crate::requests::RequestUrls;
use crate::ws::WsClient;
use serde_json::{Value, json};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{BrowserSessionHint, CaptureKind, Secret};

const COOKIE_POLL: Duration = Duration::from_secs(1);
const STARTUP: Duration = Duration::from_secs(20);
const MAX_TRACKED_REQUESTS: usize = 512;

/// Why a browser-session capture produced no secret.
#[derive(Debug, PartialEq, Eq)]
pub enum CaptureError {
    /// No Edge or Chrome installation was found.
    NoBrowser,
    /// The login URL is not a plain `https` URL.
    BadLoginUrl,
    /// A cookie hint names a bare suffix such as `com` instead of one site.
    BroadCookieDomain,
    /// The user closed the login window first.
    Closed,
    /// The caller set the cancel flag.
    Cancelled,
    /// The deadline passed.
    TimedOut,
    /// Launch or `DevTools` failure. The text is for logs only; `Display`
    /// never shows it.
    Protocol(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBrowser => {
                f.write_str("No Edge or Chrome browser was found for the sign-in window.")
            }
            Self::BadLoginUrl => {
                f.write_str("The source sent a sign-in link that cannot be opened.")
            }
            Self::BroadCookieDomain => {
                f.write_str("The source asked for the cookies of a whole domain suffix.")
            }
            Self::Closed => f.write_str("The sign-in window was closed before sign-in finished."),
            Self::Cancelled => f.write_str("Sign-in was cancelled."),
            Self::TimedOut => f.write_str("Sign-in timed out. Try again."),
            Self::Protocol(_) => {
                f.write_str("The sign-in window could not start or stopped answering.")
            }
        }
    }
}

/// First installed Edge or Chrome executable.
pub fn find_browser() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let base = PathBuf::from(base);
            candidates.push(base.join("Microsoft/Edge/Application/msedge.exe"));
            candidates.push(base.join("Google/Chrome/Application/chrome.exe"));
        }
    }
    candidates.push(PathBuf::from(
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    ));
    candidates.push(PathBuf::from(
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ));
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in [
                "microsoft-edge",
                "google-chrome",
                "chromium",
                "chromium-browser",
            ] {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

struct Session {
    child: Child,
    profile: PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

/// Fresh directory only this user can read: it will hold `DevToolsActivePort`
/// and the login cookies. Fails when the path already exists.
fn private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(path)
    }
}

fn launch(browser: &Path, url: &str) -> Result<Session, CaptureError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let profile = std::env::temp_dir().join(format!("timbre-login-{}-{nanos}", std::process::id()));
    private_dir(&profile).map_err(|e| CaptureError::Protocol(e.to_string()))?;
    // Accepted risk: while this window is open, any local process of any user
    // can attach to the loopback DevTools port and read the login cookies.
    // `--remote-debugging-pipe` would close that, but passing it fds 3/4 needs
    // unsafe code; the window lives only until the value is captured.
    let child = Command::new(browser)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-sync",
            "--window-size=520,760",
        ])
        .arg(format!("--app={url}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(child) => Ok(Session { child, profile }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&profile);
            Err(CaptureError::Protocol(e.to_string()))
        }
    }
}

fn check_stop(cancel: &AtomicBool, deadline: Instant, s: &mut Session) -> Result<(), CaptureError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CaptureError::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(CaptureError::TimedOut);
    }
    if !matches!(s.child.try_wait(), Ok(None)) {
        return Err(CaptureError::Closed);
    }
    Ok(())
}

fn devtools_port(
    s: &mut Session,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(u16, String), CaptureError> {
    let file = s.profile.join("DevToolsActivePort");
    let until = Instant::now() + STARTUP;
    loop {
        check_stop(cancel, deadline, s)?;
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next())
                && let Ok(port) = port.trim().parse::<u16>()
            {
                return Ok((port, path.trim().to_owned()));
            }
        }
        if Instant::now() >= until {
            return Err(CaptureError::Protocol("DevTools did not start".to_owned()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Open `hint.login_url` and block until the declared value appears, the
/// window closes, the deadline passes, or `cancel` is set.
///
/// # Errors
/// Returns a [`CaptureError`] for every outcome without a captured value.
pub fn capture_session(
    hint: &BrowserSessionHint,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Secret<String>, CaptureError> {
    if !is_safe_login_url(&hint.login_url) {
        return Err(CaptureError::BadLoginUrl);
    }
    if hint.capture_kind != CaptureKind::NetworkHeader
        && !is_scoped_cookie_domain(&hint.cookie_domain)
    {
        return Err(CaptureError::BroadCookieDomain);
    }
    let browser = find_browser().ok_or(CaptureError::NoBrowser)?;
    let mut session = launch(&browser, &hint.login_url)?;
    let (port, path) = devtools_port(&mut session, cancel, deadline)?;
    let ws = WsClient::connect(port, &path).map_err(|e| CaptureError::Protocol(e.to_string()))?;
    let mut cap = Capture {
        hint,
        ws,
        next_id: 1,
        cookie_req: None,
        last_cookie_poll: Instant::now()
            .checked_sub(COOKIE_POLL)
            .unwrap_or_else(Instant::now),
        last_header: None,
        urls: RequestUrls::new(MAX_TRACKED_REQUESTS),
    };
    if hint.capture_kind == CaptureKind::NetworkHeader {
        cap.send(json!({"method": "Target.setAutoAttach",
            "params": {"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}}))?;
    }
    loop {
        if let Err(err) = check_stop(cancel, deadline, &mut session) {
            return close_outcome(err, &mut cap.last_header);
        }
        cap.maybe_poll_cookies()?;
        let msg = match cap.ws.poll_text() {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).unwrap_or(Value::Null),
            Ok(None) => continue,
            // The browser can drop the socket a moment before its process
            // exits, so a lost socket counts as a closed window.
            Err(_) => {
                let err = check_stop(cancel, deadline, &mut session)
                    .err()
                    .unwrap_or(CaptureError::Closed);
                return close_outcome(err, &mut cap.last_header);
            }
        };
        if let Some(found) = cap.handle(&msg)? {
            let _ = cap.send(json!({"method": "Browser.close"}));
            return Ok(found);
        }
    }
}

/// A closed window still yields the cookie header kept for that case.
fn close_outcome(
    err: CaptureError,
    last_header: &mut Option<Secret<String>>,
) -> Result<Secret<String>, CaptureError> {
    match (err, last_header.take()) {
        (CaptureError::Closed, Some(header)) => Ok(header),
        (err, _) => Err(err),
    }
}

struct Capture<'a> {
    hint: &'a BrowserSessionHint,
    ws: WsClient,
    next_id: u64,
    cookie_req: Option<u64>,
    last_cookie_poll: Instant,
    last_header: Option<Secret<String>>,
    urls: RequestUrls,
}

impl Capture<'_> {
    fn send(&mut self, mut msg: Value) -> Result<u64, CaptureError> {
        let id = self.next_id;
        self.next_id += 1;
        if let Some(obj) = msg.as_object_mut() {
            obj.insert("id".to_owned(), json!(id));
        }
        self.ws
            .send_text(&msg.to_string())
            .map_err(|e| CaptureError::Protocol(e.to_string()))?;
        Ok(id)
    }

    fn maybe_poll_cookies(&mut self) -> Result<(), CaptureError> {
        if self.hint.capture_kind != CaptureKind::NetworkHeader
            && self.cookie_req.is_none()
            && self.last_cookie_poll.elapsed() >= COOKIE_POLL
        {
            self.cookie_req =
                Some(self.send(json!({"method": "Storage.getCookies", "params": {}}))?);
            self.last_cookie_poll = Instant::now();
        }
        Ok(())
    }

    fn handle(&mut self, msg: &Value) -> Result<Option<Secret<String>>, CaptureError> {
        if let Some(id) = msg.get("id").and_then(Value::as_u64)
            && Some(id) == self.cookie_req
        {
            self.cookie_req = None;
            let cookies = msg.get("result").map_or_else(Vec::new, parse_cookies);
            if let Some(found) = evaluate_cookies(self.hint, &cookies) {
                return Ok(Some(found));
            }
            if self.hint.capture_kind == CaptureKind::CookieHeader
                && self.hint.cookie_names.is_empty()
            {
                self.last_header = scoped_cookie_header(self.hint, &cookies);
            }
            return Ok(None);
        }
        let params = msg.get("params");
        let field = |name: &str| params.and_then(|p| p.get(name));
        match msg.get("method").and_then(Value::as_str) {
            Some("Target.attachedToTarget") => {
                if let Some(sid) = field("sessionId").and_then(Value::as_str) {
                    self.send(json!({"sessionId": sid, "method": "Network.enable", "params": {}}))?;
                    self.send(
                        json!({"sessionId": sid, "method": "Runtime.runIfWaitingForDebugger"}),
                    )?;
                }
                Ok(None)
            }
            Some("Network.requestWillBeSent") => {
                let Some(req) = field("request") else {
                    return Ok(None);
                };
                let url = req.get("url").and_then(Value::as_str).unwrap_or_default();
                if let Some(rid) = field("requestId").and_then(Value::as_str) {
                    self.urls.insert(rid, url);
                }
                Ok(req
                    .get("headers")
                    .and_then(Value::as_object)
                    .and_then(|h| match_header(self.hint, url, h)))
            }
            Some("Network.requestWillBeSentExtraInfo") => {
                let rid = field("requestId").and_then(Value::as_str);
                let url = rid.and_then(|r| self.urls.get(r)).unwrap_or_default();
                Ok(field("headers")
                    .and_then(Value::as_object)
                    .and_then(|h| match_header(self.hint, url, h)))
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureError, close_outcome};
    use timbre_client_kernel::Secret;

    #[test]
    fn closing_the_window_keeps_the_last_cookie_header() {
        let mut kept = Some(Secret::new("a=1".to_owned()));
        let got = close_outcome(CaptureError::Closed, &mut kept);
        assert_eq!(got.ok().map(Secret::into_inner).as_deref(), Some("a=1"));

        let mut kept = Some(Secret::new("a=1".to_owned()));
        assert!(matches!(
            close_outcome(CaptureError::Cancelled, &mut kept),
            Err(CaptureError::Cancelled)
        ));
        assert!(matches!(
            close_outcome(CaptureError::Closed, &mut None),
            Err(CaptureError::Closed)
        ));
    }
}
