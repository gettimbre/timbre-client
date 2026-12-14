//! `install.sh` run end to end against stub `curl` and `uname` commands, so
//! no network is touched: the stub serves a fixture archive and logs its
//! arguments and stdin.
#![cfg(unix)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const TOKEN: &str = "tok-not-real-7f3a";

const CURL: &str = r#"#!/bin/sh
out= fmt= url=
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift 2 ;;
        -w) fmt=$2; shift 2 ;;
        -H) printf '%s\n' "$2" >>"$STUB_LOG/argv"; shift 2 ;;
        -K) cat >>"$STUB_LOG/config"; shift 2 ;;
        -*) shift ;;
        *) url=$1; shift ;;
    esac
done
printf '%s\n' "$url" >>"$STUB_LOG/argv"
case "$url" in
    */releases/latest) printf '{"tag_name": "v9.9.9"}' >"$out" ;;
    *) cp "$STUB_FIXTURES/${url##*/}" "$out" || { printf 404; exit 0; } ;;
esac
[ -z "$fmt" ] || printf 200
"#;

const UNAME: &str = r#"#!/bin/sh
case "$1" in -s) echo Linux ;; -m) echo x86_64 ;; *) echo Linux ;; esac
"#;

const FIXTURE: &str = r#"set -eu
cd "$1"
mkdir pkg
printf '#!/bin/sh\n' >pkg/timbre-desktop
printf 'png' >pkg/timbre.png
name=timbre-desktop-v9.9.9-x86_64-unknown-linux-gnu.tar.gz
(cd pkg && tar -czf "../$name" timbre-desktop timbre.png)
if command -v sha256sum >/dev/null 2>&1; then sum=$(sha256sum "$name" | cut -d ' ' -f 1)
else sum=$(shasum -a 256 "$name" | cut -d ' ' -f 1); fi
printf '%s  %s\n' "$sum" "$name" >SHA256SUMS.txt
"#;

struct Sandbox {
    root: PathBuf,
}

fn ensure(ok: bool, what: &str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(format!("{what} failed")))
    }
}

impl Sandbox {
    fn new(tag: &str) -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let root = std::env::temp_dir().join(format!("install-sh-{tag}-{nanos}"));
        for sub in ["bin", "log", "fixtures", "home", "tmp"] {
            fs::create_dir_all(root.join(sub))?;
        }
        for (name, body) in [("curl", CURL), ("uname", UNAME)] {
            let path = root.join("bin").join(name);
            fs::write(&path, body)?;
            let status = Command::new("chmod").arg("755").arg(&path).status()?;
            ensure(status.success(), "chmod")?;
        }
        let status = Command::new("sh")
            .args(["-c", FIXTURE, "fixture"])
            .arg(root.join("fixtures"))
            .status()?;
        ensure(status.success(), "fixture")?;
        Ok(Self { root })
    }

    fn run(&self, install_dir: &Path, token: Option<&str>) -> io::Result<Output> {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../install.sh");
        let inherited = std::env::var("PATH").map_err(io::Error::other)?;
        let path = format!("{}:{inherited}", self.root.join("bin").display());
        let mut cmd = Command::new("sh");
        cmd.arg(script)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("TIMBRE_INSTALL_DIR", install_dir)
            .env("STUB_LOG", self.root.join("log"))
            .env("STUB_FIXTURES", self.root.join("fixtures"));
        if let Some(token) = token {
            cmd.env("GH_TOKEN", token);
        }
        cmd.output()
    }

    fn log(&self, name: &str) -> String {
        fs::read_to_string(self.root.join("log").join(name)).unwrap_or_default()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_token_reaches_curl_through_stdin_and_never_its_arguments() {
    let sb = Sandbox::new("token").unwrap();
    let out = sb.run(&sb.root.join("home/bin"), Some(TOKEN)).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(sb.root.join("home/bin/timbre-desktop").is_file());
    assert!(!sb.log("argv").contains(TOKEN), "argv: {}", sb.log("argv"));
    assert_eq!(
        sb.log("config"),
        format!("header = \"Authorization: Bearer {TOKEN}\"\n")
    );
}

#[test]
fn a_control_character_in_the_install_dir_stops_before_anything_is_written() {
    let sb = Sandbox::new("ctrl").unwrap();
    let dir = sb.root.join("home/bin\nExec=/tmp/other");
    let out = sb.run(&dir, None).unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("control character"));
    assert!(!dir.exists());
    assert!(
        !sb.root
            .join("home/.local/share/applications/timbre.desktop")
            .exists()
    );
    assert!(
        !sb.log("argv").contains(".tar.gz"),
        "argv: {}",
        sb.log("argv")
    );
}
