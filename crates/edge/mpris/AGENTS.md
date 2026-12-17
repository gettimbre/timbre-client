# timbre-edge-mpris

## Purpose

Tier-1 Linux MPRIS2 D-Bus adapter (`org.mpris.MediaPlayer2` and
`org.mpris.MediaPlayer2.Player` at `/org/mpris/MediaPlayer2`) exposing Timbre
playback state, track metadata, cached cover artwork URIs, live playhead
position, and transport controls over the user session bus, with a zero-cost
no-op stub on non-Linux desktop platforms.

## Dependencies

- `timbre-client-kernel`
- External crates listed in `deps.allow`: `url`, `zbus` (Linux target only).

## Invariants

- Claims `org.mpris.MediaPlayer2.timbre` on the session bus without displacing
  an existing owner (`DoNotQueue`), falling back to
  `org.mpris.MediaPlayer2.timbre.instance<pid>` when another instance already
  owns the primary name.
- All D-Bus connection setup, artwork path resolution, and signal emission run
  on a dedicated background worker thread so UI calls never block on IPC or
  disk I/O.
- `Position` is read directly from the shared lock-free `PlaybackClock`
  (smoothed briefly while an asynchronous seek is in flight) and never emits
  periodic `PropertiesChanged` signals; discontinuous jumps emit `Seeked`.
- `PropertiesChanged` updates are coalesced and diffed so each state transition
  emits one signal containing only changed fields.
- Incoming D-Bus transport commands are delivered through a bounded pure-`std`
  async queue (`MprisCommandQueue`) that wakes the UI event loop immediately.
- Missing or unavailable session D-Bus daemons degrade cleanly to a no-op
  without failing application startup.
- Every `LogEvent` declared here carries the `mpris.` prefix.

## Failures

- This crate does not declare fatal `FailureCode` values; session-bus errors
  are logged non-fatally via `mpris.unavailable` and `mpris.signal_failed`.
- Log events: `mpris.registered`, `mpris.unavailable`, `mpris.signal_failed`,
  `mpris.stopped`.
