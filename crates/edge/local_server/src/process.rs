//! Sidecar subprocess spawning, CLI provisioning, and clean stdin-EOF shutdown.

use crate::config::{
    LOCAL_DEVICE_LABEL, LOCAL_USER, parse_device_key_stdout, parse_first_device_id,
    parse_listening_url,
};
use crate::events::{failures, log_events};
use crate::sidecar_log::SidecarLog;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, RecoveryKind, Secret,
};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

pub(crate) struct RunningSidecar {
    pub(crate) binary: PathBuf,
    pub(crate) config_path: PathBuf,
    pub(crate) base_url: String,
    stdin: Option<ChildStdin>,
    child: Child,
}

impl RunningSidecar {
    pub(crate) fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) fn shutdown(mut self) {
        // Closing piped stdin triggers `--exit-on-stdin-eof` graceful shutdown.
        drop(self.stdin.take());
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn provision_local_key(
    binary: &Path,
    config_path: &Path,
    logger: &dyn Logger,
) -> Fallible<Secret<String>> {
    // Idempotently ensure the local admin user exists; `auth.exists` is expected on re-runs.
    let add_out = run_cli(binary, config_path, &["user", "add", LOCAL_USER, "--admin"])?;
    if !add_out.status.success() {
        let stdout = String::from_utf8_lossy(&add_out.stdout);
        if !stdout.contains("auth.exists") {
            return Err(bootstrap_err(format!(
                "user add failed ({:?}): {}",
                add_out.status.code(),
                stdout.trim()
            )));
        }
    }

    let issue_out = run_cli(
        binary,
        config_path,
        &["device", "issue", LOCAL_USER, LOCAL_DEVICE_LABEL],
    )?;
    let issue_stdout = String::from_utf8_lossy(&issue_out.stdout);
    if issue_out.status.success()
        && let Some(key) = parse_device_key_stdout(&issue_stdout)
    {
        logger.emit(
            Level::Info,
            log_events::BOOTSTRAPPED,
            &[("action", "issued".log_value())],
        );
        return Ok(Secret::new(key));
    }

    // Recover automatically if the local user ever hits the 64-device cap by reissuing one.
    if issue_stdout.contains("auth.device_limit_reached") {
        let list_out = run_cli(binary, config_path, &["device", "list", LOCAL_USER])?;
        let list_stdout = String::from_utf8_lossy(&list_out.stdout);
        if list_out.status.success()
            && let Some(device_id) = parse_first_device_id(&list_stdout)
        {
            let rot_out = run_cli(binary, config_path, &["device", "reissue", &device_id])?;
            let rot_stdout = String::from_utf8_lossy(&rot_out.stdout);
            if rot_out.status.success()
                && let Some(key) = parse_device_key_stdout(&rot_stdout)
            {
                logger.emit(
                    Level::Info,
                    log_events::BOOTSTRAPPED,
                    &[("action", "reissued".log_value())],
                );
                return Ok(Secret::new(key));
            }
        }
    }

    Err(bootstrap_err(format!(
        "device issue failed ({:?}): {}",
        issue_out.status.code(),
        issue_stdout.trim()
    )))
}

pub(crate) fn spawn_sidecar(
    binary: &Path,
    config_path: &Path,
    log_path: &Path,
) -> Fallible<RunningSidecar> {
    let mut cmd = base_command(binary, config_path);
    cmd.env("TIMBRE_LOG", "info")
        .args(["serve", "--exit-on-stdin-eof"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| {
        Box::new(
            ClientFailure::new(
                failures::SPAWN_FAILED,
                RecoveryKind::Internal,
                "Could not launch the local Timbre server process.",
            )
            .with_detail(format!("{}: {err}", binary.display())),
        )
    })?;
    let stdin = child.stdin.take();
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(startup_err("piped stdout missing on sidecar"));
    };

    let log = SidecarLog::open(log_path);
    if let Some(stderr) = child.stderr.take() {
        let log = log.clone();
        let _ = std::thread::Builder::new()
            .name("timbre-sidecar-stderr".to_owned())
            .spawn(move || log.drain(stderr));
    }

    let (tx, rx) = mpsc::sync_channel::<Result<String, String>>(1);
    let _ = std::thread::Builder::new()
        .name("timbre-sidecar-stdout".to_owned())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let mut reported = false;
            let mut tail = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        log.write(&line);
                        if !reported {
                            if let Some(url) = parse_listening_url(&line) {
                                let _ = tx.send(Ok(url));
                                reported = true;
                            } else {
                                tail.clone_from(&line);
                            }
                        }
                    }
                }
            }
            if !reported {
                let _ = tx.send(Err(tail.trim().to_owned()));
            }
        });

    let base_url = match rx.recv_timeout(STARTUP_TIMEOUT) {
        Ok(Ok(url)) => url,
        Ok(Err(last_line)) => {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            return Err(startup_err(format!(
                "sidecar exited before listening: {last_line}"
            )));
        }
        Err(_) => {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            return Err(startup_err("timed out waiting for http.listening"));
        }
    };

    Ok(RunningSidecar {
        binary: binary.to_path_buf(),
        config_path: config_path.to_path_buf(),
        base_url,
        stdin,
        child,
    })
}

fn run_cli(binary: &Path, config_path: &Path, args: &[&str]) -> Fallible<std::process::Output> {
    let mut cmd = base_command(binary, config_path);
    cmd.env("TIMBRE_LOG", "warn")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.output().map_err(|err| {
        Box::new(
            ClientFailure::new(
                failures::SPAWN_FAILED,
                RecoveryKind::Internal,
                "Could not execute the local Timbre server binary.",
            )
            .with_detail(format!("{}: {err}", binary.display())),
        )
    })
}

fn base_command(binary: &Path, config_path: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.arg("--config").arg(config_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn bootstrap_err(detail: String) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::BOOTSTRAP_FAILED,
            RecoveryKind::Internal,
            "Could not initialize the local Timbre account.",
        )
        .with_detail(detail),
    )
}

fn startup_err(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::STARTUP_TIMEOUT,
            RecoveryKind::ServerUnreachable,
            "The local Timbre server did not finish starting in time.",
        )
        .with_detail(detail.into()),
    )
}
