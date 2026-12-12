<p align="center">
  <img src="docs/assets/timbre-icon.png" alt="Timbre icon" width="96" height="96" />
</p>

<h1 align="center">Timbre</h1>

<p align="center">
  Native GPU-rendered desktop client for the <strong>Timbre</strong> music server.<br />
  Built in Rust with GPUI, post-quantum TLS, and a real-time-safe gapless audio engine.
</p>

<p align="center">
  <img src="docs/screenshots/timbre-demo.webp" alt="Timbre desktop live demo" width="100%" />
</p>

<p align="center">
  <sub>Pure Dark · smooth scroll · spring navigation · instant Album Detail · live Aura palette · Expand · Queue &amp; Lyrics · Light</sub>
</p>

---

## Interface

Three visual surfaces share one layout: obsidian monochrome **Pure**, artwork-derived **Aura** (deterministic 3-stop smoked palette extracted from the active cover), and porcelain **Light**.

| Pure — Album Library | Aura — Album Detail |
| :---: | :---: |
| ![Pure album library](docs/screenshots/pure-albums.png) | ![Aura album detail](docs/screenshots/aura-album-detail.png) |
| **Expand — Now Playing** | **Queue Drawer** |
| ![Expand now playing](docs/screenshots/aura-expand.png) | ![Queue drawer](docs/screenshots/aura-queue.png) |
| **Lyrics Drawer** | **Light Mode** |
| ![Lyrics drawer](docs/screenshots/aura-lyrics.png) | ![Light theme album library](docs/screenshots/light-albums.png) |

---

## Highlights

- **GPU-native UI (`GPUI`)** — Smooth high-refresh-rate wheel and fractional touchpad scrolling, cached catalog panes, animated 3D acoustic status sphere, spring-physics synced lyrics, and tri-pool bounded GPU cover caches (`384` mini, `128` thumbnail, `16` hero).
- **Gapless RT-safe audio pipeline** — Pure-Rust decoding via `symphonia` (`opt-simd`) and `opus-pure` (FLAC, ALAC, WAV, AIFF, MP3, AAC, Vorbis, Ogg Opus), continuous `rubato` sample-rate conversion, peak-clamped ReplayGain with C1 soft-clipping, lock-free `rtrb` SPSC rings, and zero-allocation `cpal` callbacks on a dedicated non-UI OS thread with click-free output switching and auto-pause on device disconnect.
- **Native `/api/v1` + post-quantum TLS** — HTTP/1.1 and HTTP/2 over `rustls` (`aws-lc-rs`), OS certificate verification with SHA-256 LAN TOFU pinning, cancelable byte-range streaming, and automatic Opus stall-recovery splicing.
- **Local-first mirror & offline bundles** — Per-server SQLite WAL mirror with versioned migrations, content-addressed offline track downloads, bounded 256 MiB disk artwork LRU (protecting offline covers), OS keychain credential storage, and an offline-safe coalescing mutation outbox.
- **Strict zero-`unsafe` codebase** — `#![forbid(unsafe_code)]`, no `unwrap`/`expect`/`panic!` outside tests, 400-line file ceiling, and strict layered crate boundaries enforced by `just ci`.

---

## Architecture

| Tier | Crates | Role |
| :--- | :--- | :--- |
| **Tier 0** | `crates/kernel`, `crates/core` | Pure Rust `std` only. Domain types, lock-free `PlaybackClock`, port traits, sync coordinator, search index, lyrics spring, ambient and 3D sphere math, outbox, and recovery routing. |
| **Tier 1** | `crates/edge/*`, `crates/backends/timbre_api` | External adapters implementing kernel ports: `http` (PQ TLS / TOFU / proxy), `storage` (SQLite WAL mirror, offline bundles, art cache), `keychain`, `palette`, `audio_dsp`, `audio_desktop`, and native Timbre `/api/v1` backend. |
| **Tier 2** | `crates/ui_gpui` | GPUI desktop shell, custom animated elements, visual tokens, and backend-decoupled `AppHost` port. |
| **App** | `apps/timbre-desktop` | Thin composition root wiring workspace crates with zero direct external dependencies, plus pure-`std` Windows `.ico` / `VS_VERSION_INFO` embedding (`build.rs`). |
| **Tooling** | `xtask` | Workspace architecture, dependency tier, file-size, naming, banned-phrase, and commit-style checks. |

---

## Keyboard Shortcuts

Single-key shortcuts stay inactive while any text field is focused. Physical key bindings work across Latin and Russian JCUKEN layouts.

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `Left` / `Right` | Seek -5 s / +5 s |
| `Ctrl+Left` / `Ctrl+Right` | Previous / Next track |
| `Ctrl+Up` / `Ctrl+Down` | Volume +5% / -5% |
| `M` | Mute / Unmute |
| `L` | Favorite active track |
| `F` | Toggle full-screen Expand view |
| `Ctrl+K` | Open Search |
| `Ctrl+B` | Toggle sidebar |
| `Ctrl+,` | Toggle Settings |
| `Alt+Left` | Navigate back |
| `Esc` | Close active overlay or popover |

---

## Building from Source

### Prerequisites

- **Rust toolchain**: pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`rust-version = "1.100"`, edition 2024).
- **Windows**: MSVC toolchain (`x86_64-pc-windows-msvc`). `apps/timbre-desktop/build.rs` embeds the multi-size application icon and version metadata automatically with zero external build dependencies.
- **Linux**: development headers for ALSA, Fontconfig, Vulkan, Wayland, XCB, and `libxkbcommon`:

  ```sh
  sudo apt-get install -y \
    libasound2-dev libfontconfig1-dev libvulkan-dev \
    libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev pkg-config
  ```

- **macOS**: Xcode Command Line Tools.
- **Server**: a running **Timbre** server exposing `/api/v1` (supports API key, Bearer, and forwarded auth; self-signed LAN certificates are verified via SHA-256 TOFU pinning on first connect).

### Build & Run

```sh
cargo build --release -p timbre-desktop --locked
```

On Windows, release builds attach the native icon and hide the console subsystem automatically. To install a Start Menu shortcut pointing at `target\release\timbre-desktop.exe`:

```powershell
powershell -ExecutionPolicy Bypass -File docs\install-windows-shortcut.ps1
```

### Quality Gate

Install the pinned gate tools and activate repository git hooks once per clone:

```sh
just setup
just ci
```

`just ci` runs `cargo fmt --check`, `cargo clippy --all-targets --all-features -D warnings`, `cargo xtask check`, `cargo deny`, `cargo machete`, `typos`, `cargo test`, and `cargo doc` with `-D warnings`.

---

## License

Licensed under [MIT](LICENSE). The Timbre server it talks to is a separate project under AGPL-3.0-only.
