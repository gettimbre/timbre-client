# timbre-desktop

## Purpose

Desktop binary composition root wiring `kernel`, `core`, `edge/*`,
`backends/timbre_api`, and `ui_gpui` into a playable pure-GPUI desktop
application for Windows, macOS, and Linux.

## Dependencies

- Workspace: `timbre-client-kernel`, `timbre-client-core`,
  `timbre-backend-api`, `timbre-edge-audio-desktop`, `timbre-edge-audio-dsp`,
  `timbre-edge-diagnostics`, `timbre-edge-http`, `timbre-edge-keychain`,
  `timbre-edge-local-server`, `timbre-edge-mpris`, `timbre-edge-palette`, `timbre-edge-storage`, `timbre-edge-update`,
  `timbre-ui-gpui`.
- Zero direct external dependencies.

## Invariants

- Implements `timbre_ui_gpui::host::AppHost` (`DesktopHost`) so `ui_gpui` stays
  strictly decoupled from `crates/backends/*`.
- Stores per-server SQLite mirrors, offline blobs, and artwork cache under the
  standard OS app data directory (`%LOCALAPPDATA%\Timbre`, `$XDG_DATA_HOME/timbre`,
  `~/Library/Application Support/Timbre`).
- Runs `cpal` audio output on a dedicated non-UI OS thread and auto-pauses on
  headphone or Bluetooth disconnect.
- On Linux, exposes `org.mpris.MediaPlayer2.timbre` on the user session D-Bus
  via `timbre-edge-mpris` so desktop status bars and `playerctl` observe live
  playback state, metadata, cached cover art, and control transport actions.
- `DesktopLogger` logs at `info` unless `TIMBRE_LOG` names another level, and
  writes from one background thread; callers never wait on disk.
- Logs live in `<data_dir>/logs/`: `timbre-desktop.log` and the sidecar's
  `local-server.log`, each rotated at 5 MB with two older files kept. Every
  line passes `Redactor` before it reaches the file, stderr, or the ring.
- The panic hook writes `<data_dir>/crashes/pending-crash-*.json`; the file is
  sent on a later run and removed once a receiver took it.
- Nothing is sent before the user agrees (`auto_report` in the prefs) or
  presses `Report`. Receivers are the connected server and, when
  `TIMBRE_TELEMETRY_URL` is set, that `https` URL. `ReportGate` limits repeats
  across restarts through `sent-reports.txt`.
- Every `FailureCode` and `LogEvent` constant declared here carries the
  `desktop.` prefix.

## Failures

- `desktop.not_connected`: an online or mirror action ran before selecting a server.
- `desktop.offline_mode`: an online-only operation (folders, scan, playlist
  create/rename/delete, or network download) was requested in offline mode.
- `desktop.missing_credential`: a saved server has no stored credential in the OS keychain.
- `desktop.server_not_found`: a requested saved server profile does not exist.
- `desktop.item_not_found`: an album or artist is missing from the local mirror
  with no server to ask.
- `desktop.unexpected_reply`: the server answered in a shape the request cannot
  produce (a `304` for an unconditional folder fetch).
