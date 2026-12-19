# Changelog

## v0.1.12

### Highlights
- **Clean CLI & Exit Codes:** `timbre-desktop --help` and `--version` now exit cleanly (`0`) before initializing audio, MPRIS, or Wayland, and fatal startup failures exit non-zero.
- **Reliable Self-Update Relaunch:** Released the single-instance lock before spawning the updated binary and added a bounded relaunch lock wait so Update & Restart never silently exits on lock contention.
- **Discoverable App Logs & Redacted Bug Reports:** Persisted rotating desktop logs to `logs/desktop.log` and added one-click Export Redacted Bug Report (with audio/display diagnostics and a pre-filled GitHub Issue link) in Settings -> Diagnostics.
- **Update Changelogs & What's New:** Parsed GitHub release notes (with bundled `CHANGELOG.md` fallback) to display crisp bullet points in the update banner, Settings -> Updates, and a dismissible What's New modal after upgrading.
- **Lyrics & Playback Polish:** Kept synced lyrics locked smoothly across focus and Wayland pauses, added Apple Wave motion presets, and hardened installer binary swaps.
