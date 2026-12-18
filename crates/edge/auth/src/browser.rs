//! Browser-session capture: the provider login page opens in a Chromium-family
//! app window (Edge, the `WebView2` engine, on Windows) with a throwaway
//! profile, and the declared cookie or request header is read over the
//! loopback `DevTools` endpoint. A separate process keeps the UI event loop and
//! the build free of an embedded webview.

use crate::capture::{
    evaluate_cookies, is_safe_login_url, is_scoped_cookie_domain, match_header, parse_cookies,
    scoped_cookie_header,
};
use crate::launch::{Session, check_stop, devtools_port, find_browser, launch};
use crate::requests::RequestUrls;
use crate::ws::WsClient;
use serde_json::{Value, json};
use std::fmt;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use timbre_client_kernel::{BrowserSessionHint, CaptureKind, Secret};

const POLL: Duration = Duration::from_millis(500);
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
    let session = launch(&browser, &hint.login_url)?;
    capture_from(&session, hint, cancel, deadline)
}

pub(crate) fn capture_from(
    session: &Session,
    hint: &BrowserSessionHint,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Secret<String>, CaptureError> {
    let (port, path) = devtools_port(&session.profile, cancel, deadline)?;
    let ws = WsClient::connect(port, &path).map_err(|e| CaptureError::Protocol(e.to_string()))?;
    let mut cap = Capture {
        hint,
        ws,
        next_id: 1,
        cookie_req: None,
        pages_req: None,
        page_seen: false,
        last_poll: None,
        last_header: None,
        urls: RequestUrls::new(MAX_TRACKED_REQUESTS),
    };
    let outcome = cap.run(cancel, deadline);
    // Killing the launcher does not reach a window it handed over.
    let _ = cap.send(json!({"method": "Browser.close"}));
    match outcome {
        Err(err) => close_outcome(err, &mut cap.last_header),
        found => found,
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

/// Whether a `Target.getTargets` answer lists a page; `None` for an error.
fn has_page(msg: &Value) -> Option<bool> {
    let targets = msg.get("result")?.get("targetInfos")?.as_array()?;
    Some(
        targets
            .iter()
            .any(|t| t.get("type").and_then(Value::as_str) == Some("page")),
    )
}

struct Capture<'a> {
    hint: &'a BrowserSessionHint,
    ws: WsClient,
    next_id: u64,
    cookie_req: Option<u64>,
    pages_req: Option<u64>,
    page_seen: bool,
    last_poll: Option<Instant>,
    last_header: Option<Secret<String>>,
    urls: RequestUrls,
}

impl Capture<'_> {
    fn run(
        &mut self,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Secret<String>, CaptureError> {
        if self.hint.capture_kind == CaptureKind::NetworkHeader {
            self.send(json!({"method": "Target.setAutoAttach",
                "params": {"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}}))?;
        }
        loop {
            check_stop(cancel, deadline)?;
            // The socket lives as long as the browser, so losing it means the
            // window is gone.
            self.poll_browser().map_err(|_| CaptureError::Closed)?;
            let msg = match self.ws.poll_text() {
                Ok(Some(text)) => serde_json::from_str::<Value>(&text).unwrap_or(Value::Null),
                Ok(None) => continue,
                Err(_) => return Err(CaptureError::Closed),
            };
            if let Some(found) = self.handle(&msg)? {
                return Ok(found);
            }
        }
    }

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

    /// Ask for the cookies, then for the open pages. In that order the cookies
    /// of a window that just closed are still looked at.
    fn poll_browser(&mut self) -> Result<(), CaptureError> {
        if self.last_poll.is_some_and(|at| at.elapsed() < POLL) {
            return Ok(());
        }
        self.last_poll = Some(Instant::now());
        if self.hint.capture_kind != CaptureKind::NetworkHeader && self.cookie_req.is_none() {
            self.cookie_req =
                Some(self.send(json!({"method": "Storage.getCookies", "params": {}}))?);
        }
        if self.pages_req.is_none() {
            self.pages_req = Some(self.send(json!({"method": "Target.getTargets", "params": {}}))?);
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
        if let Some(id) = msg.get("id").and_then(Value::as_u64)
            && Some(id) == self.pages_req
        {
            self.pages_req = None;
            // Edge can keep running in the background after its last window.
            match has_page(msg) {
                Some(true) => self.page_seen = true,
                Some(false) if self.page_seen => return Err(CaptureError::Closed),
                _ => {}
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
