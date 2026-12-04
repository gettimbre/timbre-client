//! Valid verbatim 16-bit FLAC generator and ephemeral `timbre.exe` harness for live E2E tests.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static E2E_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str) -> Self {
        let n = E2E_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::create_dir_all(&path);
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct ChildGuard(Child);

impl ChildGuard {
    pub(crate) fn new(child: Child) -> Self {
        Self(child)
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn find_timbre_bin() -> PathBuf {
    if let Ok(explicit) = std::env::var("TIMBRE_BIN")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir);
    workspace_root
        .parent()
        .unwrap_or(workspace_root)
        .join("timbre")
        .join("target")
        .join("debug")
        .join(if cfg!(windows) {
            "timbre.exe"
        } else {
            "timbre"
        })
}

pub(crate) fn reserve_local_port() -> u16 {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        unreachable!();
    };
    let Ok(addr) = listener.local_addr() else {
        unreachable!();
    };
    addr.port()
}

pub(crate) fn run_timbre_cli(bin: &Path, config: &Path, args: &[&str]) -> String {
    let output = Command::new(bin)
        .arg("--config")
        .arg(config)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let Ok(out) = output else {
        unreachable!();
    };
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "timbre CLI {args:?} failed (status={:?})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    stdout
}

/// Build a valid 2-second 48 kHz stereo verbatim 16-bit FLAC file (decodable
/// and seekable by Symphonia and transcodable to Ogg Opus by Timbre).
pub(crate) fn make_valid_flac(sample_rate: u32, channels: u8, duration_secs: usize) -> Vec<u8> {
    let ch = usize::from(channels);
    let total_frames = usize::try_from(sample_rate).unwrap_or(48_000) * duration_secs;
    let block_size: usize = 1024;
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");

    // STREAMINFO metadata block (last = 1, type = 0, len = 34).
    out.push(0x80);
    out.extend_from_slice(&[0, 0, 34]);
    let bs_u16 = u16::try_from(block_size).unwrap_or(1024);
    out.extend_from_slice(&bs_u16.to_be_bytes());
    out.extend_from_slice(&bs_u16.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);

    let total_u64 = u64::try_from(total_frames).unwrap_or(0);
    let packed: u64 = (u64::from(sample_rate) << 44)
        | (u64::from(channels.saturating_sub(1)) << 41)
        | (15u64 << 36)
        | (total_u64 & 0x000F_FFFF_FFFF);
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0u8; 16]);

    let mut frame_num = 0u32;
    let mut pos = 0usize;
    while pos < total_frames {
        let cur_bs = (total_frames - pos).min(block_size);
        let frame_start = out.len();
        out.extend_from_slice(&[0xFF, 0xF8]);
        let bs_code: u8 = if cur_bs == 1024 { 0x0A } else { 0x07 };
        let sr_code: u8 = match sample_rate {
            44_100 => 0x09,
            48_000 => 0x0A,
            _ => 0x0C,
        };
        out.push((bs_code << 4) | sr_code);
        out.push((channels.saturating_sub(1) << 4) | (0x04 << 1));
        write_utf8_u32(frame_num, &mut out);
        if bs_code == 0x07 {
            let bs_m1 = u16::try_from(cur_bs.saturating_sub(1)).unwrap_or(0);
            out.extend_from_slice(&bs_m1.to_be_bytes());
        }
        if sr_code == 0x0C {
            let sr_u16 = u16::try_from(sample_rate).unwrap_or(48_000);
            out.extend_from_slice(&sr_u16.to_be_bytes());
        }
        let header_crc = crc8_flac(out.get(frame_start..).unwrap_or(&[]));
        out.push(header_crc);

        for c in 0..ch {
            out.push(0x02);
            for i in 0..cur_bs {
                let phase = i16::try_from((pos + i) % 109).unwrap_or(0);
                let sample: i16 = if (c % 2) == 0 {
                    (phase - 54).saturating_mul(200)
                } else {
                    (54 - phase).saturating_mul(200)
                };
                out.extend_from_slice(&sample.to_be_bytes());
            }
        }
        let frame_crc = crc16_flac(out.get(frame_start..).unwrap_or(&[]));
        out.extend_from_slice(&frame_crc.to_be_bytes());
        pos += cur_bs;
        frame_num += 1;
    }
    out
}

fn write_utf8_u32(val: u32, out: &mut Vec<u8>) {
    if val < 0x80 {
        out.push(u8::try_from(val).unwrap_or(0));
    } else if val < 0x800 {
        out.push(u8::try_from(0xC0 | (val >> 6)).unwrap_or(0));
        out.push(u8::try_from(0x80 | (val & 0x3F)).unwrap_or(0));
    } else {
        out.push(u8::try_from(0xE0 | (val >> 12)).unwrap_or(0));
        out.push(u8::try_from(0x80 | ((val >> 6) & 0x3F)).unwrap_or(0));
        out.push(u8::try_from(0x80 | (val & 0x3F)).unwrap_or(0));
    }
}

fn crc8_flac(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn crc16_flac(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}
