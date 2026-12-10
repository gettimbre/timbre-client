//! Isolated `timbre` + `provider-fixture` process harness for live federation E2E tests.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{AuthCredential, Backend, NoopLogger, ProviderHealth, Secret, ServerId};
use timbre_edge_audio_dsp::StreamWriter;
use timbre_edge_http::{HttpClient, HttpClientConfig, StreamConsumer};
use timbre_edge_storage::SqliteStorage;

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("{prefix}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).map_err(|e| format!("create temp dir: {e}"))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) struct TestStreamConsumer {
    pub(crate) writer: StreamWriter,
    pub(crate) cancel: Arc<AtomicBool>,
}

impl StreamConsumer for TestStreamConsumer {
    fn on_chunk(&mut self, chunk: &[u8]) -> bool {
        self.writer
            .push_chunk_blocking(chunk, || self.cancel.load(Ordering::Acquire))
    }

    fn on_eof(&mut self) {
        self.writer.finish();
    }

    fn on_error(&mut self, message: String) {
        self.writer.fail(message);
    }
}

pub(crate) fn fixture_pattern_byte(pos: u64) -> u8 {
    let mixed = (pos ^ (pos >> 8) ^ (pos >> 16))
        .wrapping_mul(31)
        .wrapping_add(17);
    let [low, ..] = mixed.to_le_bytes();
    low
}

fn env_required(name: &str) -> Result<String, String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("set {name} to run this ignored live federation E2E test"))
}

fn reserve_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind port: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("local addr: {e}"))
}

fn run_cli(bin: &Path, cfg: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .arg("--config")
        .arg(cfg)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("run timbre CLI {args:?}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(format!(
            "CLI {args:?} failed: stdout={stdout}\nstderr={stderr}"
        ));
    }
    Ok(stdout)
}

pub(crate) struct LiveFedEnv {
    _tmp: TempDir,
    _child: ChildGuard,
    pub(crate) backend: TimbreApiBackend,
    pub(crate) storage: SqliteStorage,
    pub(crate) server_id: ServerId,
}

pub(crate) fn boot_federated_server() -> Result<LiveFedEnv, String> {
    let timbre_bin = PathBuf::from(env_required("TIMBRE_BIN")?);
    let fixture_bin = PathBuf::from(env_required("TIMBRE_FIXTURE_BIN")?);
    let fixture_sha = env_required("TIMBRE_FIXTURE_SHA256")?;
    if !timbre_bin.exists() {
        return Err(format!("missing {}", timbre_bin.display()));
    }
    if !fixture_bin.exists() {
        return Err(format!("missing {}", fixture_bin.display()));
    }

    let tmp = TempDir::new("timbre_client_fed_e2e")?;
    let data_dir = tmp.path().join("server_data");
    let client_dir = tmp.path().join("client_data");
    let music_dir = tmp.path().join("music");
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("server_data: {e}"))?;
    std::fs::create_dir_all(&music_dir).map_err(|e| format!("music: {e}"))?;

    let port = reserve_port()?;
    let cfg_path = tmp.path().join("timbre.toml");
    let toml_path = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let cfg = format!(
        "[server]\ndata_dir = \"{}\"\n\n[http]\nlisten = [\"127.0.0.1:{port}\"]\n\n[library]\nroots = [\"{}\"]\nscan_on_start = false\nwatch = false\n\n[tls]\nenabled = false\n\n[providers.plugins.fixture]\nbinary = \"{}\"\nsha256 = \"{}\"\nrequires_account = true\n",
        toml_path(&data_dir),
        toml_path(&music_dir),
        toml_path(&fixture_bin),
        fixture_sha,
    );
    std::fs::write(&cfg_path, cfg).map_err(|e| format!("write timbre.toml: {e}"))?;

    let _ = run_cli(&timbre_bin, &cfg_path, &["user", "add", "alice"])?;
    let _ = run_cli(
        &timbre_bin,
        &cfg_path,
        &["user", "grant", "alice", "api.listen"],
    )?;
    let issued = run_cli(
        &timbre_bin,
        &cfg_path,
        &["device", "issue", "alice", "fed-e2e"],
    )?;
    let api_key = issued
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('{'))
        .ok_or_else(|| format!("device issue returned no key: {issued}"))?
        .to_owned();

    let stderr_path = tmp.path().join("server_stderr.log");
    let stderr_file =
        std::fs::File::create(&stderr_path).map_err(|e| format!("stderr log: {e}"))?;
    let child = ChildGuard(
        Command::new(&timbre_bin)
            .arg("--config")
            .arg(&cfg_path)
            .arg("serve")
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file))
            .spawn()
            .map_err(|e| format!("spawn timbre serve: {e}"))?,
    );

    let http = HttpClient::new(HttpClientConfig {
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .map_err(|e| format!("http client: {e:?}"))?;
    let backend = TimbreApiBackend::new(
        Arc::new(http),
        TimbreApiConfig::new(
            format!("http://127.0.0.1:{port}"),
            AuthCredential::ApiKey(Secret::new(api_key)),
        ),
    )
    .map_err(|e| format!("backend: {e:?}"))?;

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut ready = false;
    while Instant::now() < deadline {
        if let Ok(providers) = backend.providers()
            && providers
                .iter()
                .any(|p| p.id == "fixture" && p.health == ProviderHealth::Ready)
        {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if !ready {
        let log = std::fs::read_to_string(&stderr_path).unwrap_or_default();
        return Err(format!(
            "timbre + provider-fixture did not become ready on port {port}\nstderr:\n{log}"
        ));
    }

    let storage = SqliteStorage::new(&client_dir, Arc::new(NoopLogger))
        .map_err(|e| format!("sqlite: {e:?}"))?;
    let server_id = ServerId::new("srv-live-fed").map_err(|e| format!("server id: {e:?}"))?;
    Ok(LiveFedEnv {
        _tmp: tmp,
        _child: child,
        backend,
        storage,
        server_id,
    })
}
