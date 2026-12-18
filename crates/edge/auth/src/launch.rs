//! Finding, starting, and cleaning up the Chromium-family browser process.

use crate::browser::CaptureError;
use crate::capture::is_safe_login_url;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const STARTUP: Duration = Duration::from_secs(20);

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

/// Open `url` in Edge or Chrome directly. The system opener can hand a link to
/// an installed app that claims its domain. `false` when no browser started.
pub fn open_in_browser(url: &str) -> bool {
    is_safe_login_url(url)
        && find_browser().is_some_and(|browser| {
            Command::new(browser)
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
        })
}

/// The launched browser and its throwaway profile; both go away on drop.
pub(crate) struct Session {
    pub(crate) child: Child,
    pub(crate) profile: PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        // A browser that outlived its launcher needs a moment to let go of the
        // profile after `Browser.close`.
        for _ in 0..40 {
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

pub(crate) fn launch(browser: &Path, url: &str) -> Result<Session, CaptureError> {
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

/// Cancel and deadline only. The launched process proves nothing: on Windows
/// `msedge.exe` can hand the window to another process and exit at once.
pub(crate) fn check_stop(cancel: &AtomicBool, deadline: Instant) -> Result<(), CaptureError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CaptureError::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(CaptureError::TimedOut);
    }
    Ok(())
}

/// Wait for the port file the browser writes into its profile.
pub(crate) fn devtools_port(
    profile: &Path,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(u16, String), CaptureError> {
    let file = profile.join("DevToolsActivePort");
    let until = Instant::now() + STARTUP;
    loop {
        check_stop(cancel, deadline)?;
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
