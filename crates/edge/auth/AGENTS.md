# timbre-edge-auth

## Purpose

Tier-1 interactive account-link adapters for the Sources setup wizard: a
one-shot loopback HTTP listener that catches an OAuth redirect on
`127.0.0.1`, and a browser-session capture that opens the provider login page
in a throwaway Chromium-family app window (Edge, the WebView2 engine, on
Windows) and reads the declared cookie or request header over the local
DevTools protocol.

## Dependencies

- Workspace: `timbre-client-kernel`.
- External (`deps.allow`): `serde_json` (DevTools messages), `url` (callback
  query parsing).

## Invariants

- The loopback listener binds only `127.0.0.1`, answers exactly one matching
  request, checks `state` before accepting a `code`, and never logs the code.
- Every blocking wait polls a caller-owned cancel flag at least every 100 ms
  and stops at its deadline; nothing here ever blocks the UI thread.
- The window counts as open while the DevTools socket answers and lists a page.
  The launched process says nothing: `msedge.exe` can hand over and exit.
- `Browser.close` is sent on every outcome, cancel included.
- The capture window runs in a fresh temporary profile that is deleted after
  the window closes; the DevTools port is loopback-only and lives only as long
  as that window. Captured values are returned to the caller and never logged.
- Accepted risk: loopback is not a boundary between local users or processes.
  While the window is open, any local process can attach to its DevTools port
  and read the login cookies. `--remote-debugging-pipe` would close this but
  needs inherited fds 3/4, which std cannot set up without `unsafe`.
- `Display` of `CaptureError` and `CallbackError` never includes raw OS or
  DevTools text; that detail stays in the variant for logs.
- Nothing reads an existing browser profile, password store, or cookie jar.
- `capture_session` opens only a plain `https` login URL with a host, no
  userinfo, and no whitespace or control characters.
- The temporary profile is created fresh (never reused) and `0o700` on Unix.
- Every captured cookie, header, and OAuth code leaves this crate as
  `Secret<String>`; `Cookie` redacts its value in `Debug`.
- Zero `unsafe`, zero panics outside tests.

## Failures

- `CallbackError` names cancel, timeout, a state mismatch, a provider
  `error=` redirect, and socket errors.
- `CaptureError` names a missing browser, an unsafe login URL, a closed window, cancel, timeout,
  and DevTools protocol errors; callers fall back to manual paste.
