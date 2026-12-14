//! One-shot OAuth redirect listener on `127.0.0.1`.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use timbre_client_kernel::Secret;

const POLL: Duration = Duration::from_millis(50);
const MAX_REQUEST_BYTES: usize = 16 * 1024;

/// Why waiting for the OAuth redirect stopped without a code.
#[derive(Debug, PartialEq, Eq)]
pub enum CallbackError {
    /// The caller set the cancel flag.
    Cancelled,
    /// The deadline passed.
    TimedOut,
    /// The redirect carried a different `state`.
    StateMismatch,
    /// The provider redirected with `error=`.
    Denied(String),
    /// The redirect carried neither `code` nor `error`.
    MissingCode,
    /// Socket failure. The text is for logs only; `Display` never shows it.
    Io(String),
}

impl fmt::Display for CallbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Sign-in was cancelled."),
            Self::TimedOut => f.write_str("Sign-in timed out. Try again."),
            Self::StateMismatch => {
                f.write_str("The sign-in response did not match this request. Try again.")
            }
            Self::Denied(reason) => write!(f, "The provider refused sign-in: {reason}"),
            Self::MissingCode => f.write_str("The sign-in response carried no code."),
            Self::Io(_) => f.write_str("The local sign-in listener failed."),
        }
    }
}

/// A bound loopback listener waiting for one redirect on `path`.
#[derive(Debug)]
pub struct LoopbackListener {
    listener: TcpListener,
    port: u16,
    path: String,
}

impl LoopbackListener {
    /// Bind `127.0.0.1:port`; when that port is taken and `allow_fallback`
    /// holds, bind a free port instead.
    ///
    /// # Errors
    /// Returns the bind error when no port could be bound.
    pub fn bind(port: u16, path: &str, allow_fallback: bool) -> io::Result<Self> {
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(l) => l,
            Err(err) if allow_fallback && port != 0 => {
                TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| err)?
            }
            Err(err) => return Err(err),
        };
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            port,
            path,
        })
    }

    /// Bound port.
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// Redirect URI to register with the provider.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.path)
    }

    /// Block until one redirect on the path arrives, the deadline passes, or
    /// `cancel` is set. Other paths (favicon) get `404` and the wait goes on.
    /// A redirect without the expected `state` gets `400` and is ignored too:
    /// any page in the browser can reach this port, so only the provider's
    /// answer to this request may end the sign-in, with a code or an `error`.
    ///
    /// # Errors
    /// Returns a [`CallbackError`] for every outcome without a usable code.
    pub fn wait_for_code(
        &self,
        expected_state: &str,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Secret<String>, CallbackError> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CallbackError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(CallbackError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    if let Some(result) = self.serve(stream, peer, expected_state) {
                        return result;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(POLL),
                Err(err) => return Err(CallbackError::Io(err.to_string())),
            }
        }
    }

    fn serve(
        &self,
        mut stream: TcpStream,
        peer: SocketAddr,
        expected_state: &str,
    ) -> Option<Result<Secret<String>, CallbackError>> {
        if !peer.ip().is_loopback() {
            return None;
        }
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let target = read_request_target(&mut stream)?;
        let Some(query) = query_for_path(&target, &self.path) else {
            respond(&mut stream, "404 Not Found", "Not found.", false);
            return None;
        };
        let outcome = evaluate_callback(&query, expected_state);
        match &outcome {
            Ok(_) => respond(
                &mut stream,
                "200 OK",
                "Connected to Timbre. You can close this tab.",
                true,
            ),
            Err(err) => respond(&mut stream, "400 Bad Request", &err.to_string(), false),
        }
        (!matches!(outcome, Err(CallbackError::StateMismatch))).then_some(outcome)
    }
}

fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < MAX_REQUEST_BYTES {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(chunk.get(..n)?);
    }
    let head = String::from_utf8_lossy(&buf);
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    (method == "GET").then(|| target.to_owned())
}

/// Query pairs of `target` when its path equals `path`.
pub fn query_for_path(target: &str, path: &str) -> Option<Vec<(String, String)>> {
    let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    (url.path() == path).then(|| url.query_pairs().into_owned().collect())
}

/// Turn callback query pairs into a code, checking `state` first.
///
/// # Errors
/// Returns the matching [`CallbackError`] for a state mismatch, a denial, or a
/// missing code.
pub fn evaluate_callback(
    query: &[(String, String)],
    expected_state: &str,
) -> Result<Secret<String>, CallbackError> {
    let get = |k: &str| {
        query
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    };
    if get("state") != Some(expected_state) {
        return Err(CallbackError::StateMismatch);
    }
    if let Some(error) = get("error") {
        let detail = get("error_description").unwrap_or(error);
        return Err(CallbackError::Denied(detail.chars().take(200).collect()));
    }
    get("code")
        .filter(|c| !c.is_empty())
        .map(|c| Secret::new(c.to_owned()))
        .ok_or(CallbackError::MissingCode)
}

fn respond(stream: &mut TcpStream, status: &str, message: &str, ok: bool) {
    let mark = if ok { "&#10003;" } else { "&#215;" };
    let safe: String = message
        .chars()
        .map(|c| match c {
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '&' => "&amp;".to_owned(),
            other => other.to_string(),
        })
        .collect();
    let body = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Timbre</title>\
<style>html,body{{height:100%;margin:0;background:#0b0b0c;color:#ececec;\
font:15px/1.5 \"Segoe UI\",system-ui,sans-serif;display:grid;place-items:center}}\
.c{{text-align:center}}.m{{font-size:34px;opacity:.85}}p{{color:#9a9a9a;margin:6px 0 0}}</style>\
</head><body><div class=\"c\"><div class=\"m\">{mark}</div><h2>{safe}</h2>\
<p>Return to Timbre.</p></div></body></html>"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}
