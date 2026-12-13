<p align="center">
  <img src="docs/assets/timbre-icon.png" alt="Timbre icon" width="96" height="96" />
</p>

<h1 align="center">Timbre</h1>

<p align="center">
  Native GPU desktop front end for the <strong>Timbre</strong> personal music platform.<br />
  Rust and GPUI, post-quantum TLS 1.3 to the server, a real-time-safe gapless audio engine.
</p>

<p align="center">
  <img src="docs/assets/timbre_01_albums_framed.png" alt="Album grid with sidebar, queue panel, and floating player bar" width="880" />
</p>

---

Timbre is a personal music platform: a server that unifies a local lossless library with out-of-process provider plugins and falls back across sources when one fails. This repository is its desktop client. It speaks the native `/api/v1` over TLS 1.3 with hybrid post-quantum key exchange, mirrors the library into local SQLite for offline use, and decodes and renders everything itself: no web view, no system media framework.

## Interface

Three themes share one layout: obsidian monochrome **Pure**, artwork-derived **Aura** (a deterministic 3-stop smoked palette extracted from the active cover), and porcelain **Light**.

The shell is Obsidian Acrylic: a slate-violet gradient with drifting tint blobs behind a translucent content card and a floating player bar, each edged by one hairline and a 1px specular top highlight. On Windows it sits over acrylic blur on a console session and turns opaque over remote desktop, where the blur is unavailable. When the server falls back to a different source than the one requested, a pill next to Now Playing names it.

<p align="center">
  <img src="docs/assets/timbre_03_album_detail_framed.png" alt="Album detail page with track list" width="440" />
  <img src="docs/assets/timbre_05_settings_framed.png" alt="Settings popover with theme, ReplayGain, motion, and output device" width="440" />
</p>

Settings holds the theme (Pure / Aura / Light), ReplayGain (Off / Track / Album), motion (Standard / Reduced), and the output device.

---

## Highlights

- **GPU-native UI (`GPUI`)** - Wheel and fractional touchpad scrolling at display rate, catalog panes behind `.cached()` boundaries, spring-physics synced lyrics, and a 3D status sphere capped at ~30 fps (33 ms frame interval): a sphere repaint dirties every ancestor view, so it stays off the display rate.
- **Artwork lanes** - A bulk lane of 10 concurrent fetches for list rows and grids plus 2 slots only focal covers may take, so the now-playing cover never waits behind a page of thumbnails. Fetches are epoch-gated, bounded-queued, and back off on transient failures; decoded covers live in tri-pool GPU caches (`384` mini, `128` thumbnail, `16` hero).
- **Gapless RT-safe audio DSP** - Pure-Rust decoding via `symphonia` (`opt-simd`) and `opus-pure` (FLAC, ALAC, WAV, AIFF, MP3, AAC, Vorbis, Ogg Opus), exact gapless delay/padding trim, BS.775 stereo downmix, continuous `rubato` sample-rate conversion, peak-clamped ReplayGain (track or album) ramped over 4 ms with C1 safety soft-clipping, 8 ms cosine fades on pause and resume, and lock-free `rtrb` PCM and timeline rings feeding zero-allocation `cpal` callbacks on a dedicated non-UI OS thread, with click-free output switching and auto-pause on device disconnect.
- **Native `/api/v1` + post-quantum TLS** - Pooled HTTP/1.1 and HTTP/2 (PING keep-alive) over `rustls` (`aws-lc-rs`) restricted to TLS 1.3 with hybrid `X25519MLKEM768` as the only key exchange, OS certificate verification with SHA-256 LAN TOFU pinning, cancelable byte-range streaming, and automatic Opus stall-recovery splicing.
- **Local-first mirror & offline bundles** - Per-server SQLite WAL mirror with versioned migrations, content-addressed offline track downloads, bounded 256 MiB disk artwork LRU (protecting offline covers), OS keychain credential storage, and an offline-safe coalescing mutation outbox.
- **Zero `unsafe`** - `unsafe_code = "forbid"` workspace-wide, no `unwrap`/`expect`/`panic!` outside tests, 400-line file ceiling, and strict layered crate boundaries enforced by `just ci`.

---

## Architecture

| Tier | Crates | Role |
| :--- | :--- | :--- |
| **Tier 0** | `crates/kernel`, `crates/core` | Pure Rust `std` only. Domain types, lock-free `PlaybackClock`, port traits, sync coordinator, search index, lyrics spring, ambient and 3D sphere math, outbox, and recovery routing. |
| **Tier 1** | `crates/edge/*`, `crates/backends/timbre_api` | External adapters implementing kernel ports: `http` (PQ TLS / TOFU / proxy), `storage` (SQLite WAL mirror, offline bundles, art cache), `keychain`, `auth` (OAuth loopback and browser-session account linking), `palette`, `audio_dsp`, `audio_desktop`, and native Timbre `/api/v1` backend. |
| **Tier 2** | `crates/ui_gpui` | GPUI desktop shell, custom animated elements, visual tokens, and backend-decoupled `AppHost` port. |
| **App** | `apps/timbre-desktop` | Thin composition root wiring workspace crates with zero direct external dependencies, plus pure-`std` Windows `.ico` / `VS_VERSION_INFO` embedding (`build.rs`). |
| **Tooling** | `xtask` | Workspace architecture, dependency tier, file-size, naming, banned-phrase, and commit-style checks. |

---

## Keyboard Shortcuts

Single-key and `Ctrl`+arrow shortcuts stay inactive while a text field is focused; `Ctrl+K`, `Ctrl+B` and `Ctrl+,` work everywhere. `Cmd` substitutes for `Ctrl` on macOS. Physical key bindings work across Latin and Russian JCUKEN layouts.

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

## Install

The repository is private: the installer scripts and the release downloads both need a GitHub token with read access to `gettimbre/timbre-client`. Put it in `GH_TOKEN` or `GITHUB_TOKEN` (`gh auth token` prints one). Without a token the installers fall back to an authenticated `gh` CLI, and otherwise stop with an unauthorized error.

Linux x86_64 and macOS arm64:

```sh
export GH_TOKEN="$(gh auth token)"
curl -fsSL -H "Authorization: Bearer $GH_TOKEN" \
  https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.sh | sh
```

Windows x64 (PowerShell 5.1 or 7):

```powershell
$env:GH_TOKEN = gh auth token
irm -Headers @{ Authorization = "Bearer $env:GH_TOKEN" } https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.ps1 | iex
```

The installers take the latest release, or the tag in `TIMBRE_VERSION`, and check the archive against the release's `SHA256SUMS.txt`, aborting on a mismatch. They put `timbre-desktop` in `$HOME/.local/bin` or `%LOCALAPPDATA%\timbre\bin`, or in `TIMBRE_INSTALL_DIR` when it is set. The Windows installer adds that directory to the user PATH when it is missing there; the shell installer prints the line to add.

The Windows installer also creates the Start Menu shortcut `Timbre.lnk`; on Linux the shell installer writes `~/.local/share/applications/timbre.desktop` with the icon at `~/.local/share/icons/hicolor/256x256/apps/timbre.png` (under `XDG_DATA_HOME` when it is set). `TIMBRE_NO_SHORTCUT=1` skips both, as does `-NoShortcut` when `install.ps1` runs as a file.

Release archives hold the bare binary plus `LICENSE` and `README.md`, and the Linux archive also the 256 px icon `timbre.png`; macOS gets no app bundle. The Linux binary is built on the current Ubuntu runner and loads the same ALSA, Fontconfig, Vulkan, Wayland, XCB and `libxkbcommon` libraries at run time that the build needs as headers.

---

## Build from Source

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

Dev and test builds keep only line tables for workspace crates and no debug info for dependencies, which keeps `target/` small while backtraces still carry file and line.

### Quality Gate

Install the pinned gate tools and activate repository git hooks once per clone:

```sh
just setup
just ci
```

`just ci` runs `cargo fmt --check`, `cargo clippy --all-targets --all-features -D warnings`, `cargo xtask check`, `cargo deny`, `cargo machete`, `typos`, `cargo test`, and `cargo doc` with `-D warnings`.

---

## License

Licensed under [MIT](LICENSE). Source: [gettimbre/timbre-client](https://github.com/gettimbre/timbre-client). The [Timbre server](https://github.com/gettimbre/timbre) it talks to is a separate project under AGPL-3.0-only.
