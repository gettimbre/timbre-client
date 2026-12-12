# Timbre Client

Native desktop and shared core client for Timbre. Every tier is kept honest by
one command: `just ci`.

## Architecture & Tiers

- **Tier 0 (`crates/kernel`, `crates/core`)**: 100% Rust `std` only. Zero
  external crates, zero GPU, zero audio device, zero network. `kernel` defines
  identifiers, domain models, lock-free `PlaybackClock`, `SyncCursor`, typed
  `ClientFailure`/`FailureCode`, `LogEvent`, `Secret<T>`, visual tokens, and
  port traits. `core` depends only on `kernel` and implements pure headless
  state machines and render math.
- **Tier 1 (`crates/edge/*`, `crates/backends/*`)**: external-facing adapters
  implementing kernel ports. Allowed to depend only on `kernel` and `edge/*`,
  plus direct external crates listed in `deps.allow`.
- **Tier 2 (`crates/ui_gpui`, planned `crates/ffi_mobile`)**: presentation
  shells. `ui_gpui` depends on `kernel`, `core`, `edge/*`, and `deps.allow`
  crates (including `gpui`). Continuous animations run inside isolated cached
  child views (`AmbientView`, `SphereView`, `LyricsView`, `ScrubberView`) via
  custom `Element::paint` and `window.request_animation_frame()` while heavy
  catalog panes stay behind `.cached()` boundaries.
- **Apps (`apps/timbre-desktop`)**: thin binary composition roots wiring
  workspace crates with zero direct external dependencies.
- **Tooling (`xtask`)**: repository quality checks (`cargo xtask check`,
  `cargo xtask commits`). Depends on no workspace crate.

## Code Rules

- `unsafe_code = "forbid"` across the workspace.
- No `unwrap`, `expect`, `panic!`, or slice indexing outside tests.
- Numeric conversions go through `From`/`TryFrom`; bounded float-to-pixel
  conversions use an isolated helper with `#[expect(..., reason = "...")]`.
- Every `.rs` file is at most 400 lines.
- Comments and identifiers are ASCII only (non-ASCII belongs in string literals
  and test fixtures such as Cyrillic search folding).
- Comments explain why the code is written that way, never narrate changes or
  conversations.
- Every `FailureCode::new(...)` and `LogEvent::new(...)` is declared once across
  the workspace and carries its crate prefix (`kernel.`, `core.`, `ui.`, ...).
- Timbre server failure codes are written only in
  `crates/kernel/src/server_code.rs` (tests may spell them out); `cargo xtask
  check` rejects such literals anywhere else.
- Every direct external dependency is listed in `deps.allow` with a reason and
  audited by `deny.toml` and `cargo machete`.

## Working on This Repository

- `just setup` installs the pinned gate tools and configures git hooks.
- `just ci` must pass before any change is complete.
- `just fix` applies formatting and machine-applicable clippy fixes.
- `just land <branch> [message-file]` squashes a local branch onto `main` after
  running `just ci` and `cargo xtask commits`.
