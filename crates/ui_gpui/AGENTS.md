# timbre-ui-gpui

## Purpose

Tier-2 pure GPUI desktop presentation crate implementing custom animated
elements (`AmbientGradientElement`, `MatrixSphereElement`,
`SpringLyricsElement`, `ScrubberElement`), monochrome and Aura visual tokens,
the backend-decoupled `AppHost` port, and the desktop application shell
(`TimbreApp`) alongside the feature-gated rendering spike.

## Dependencies

- Workspace: `timbre-client-kernel`, `timbre-client-core`,
  `timbre-edge-auth`, `timbre-edge-mpris`, `timbre-edge-palette`,
  `timbre-edge-update`.
- Must NOT depend on `crates/backends/*`.
- External (`deps.allow`): `gpui`, `gpui_platform`, `image`.

## Invariants

- Continuous animations run inside isolated child views via custom
  `Element::paint`, `window.request_animation_frame()`, and
  `window.with_element_state(...)`, reading `Arc<PlaybackClock>` while heavy
  catalog panes stay behind `.cached()` boundaries.
- `AmbientGradientElement` throttles `160x100` CPU updates to ~30 Hz and calls
  `window.drop_image(...)` whenever replacing a cached `RenderImage` so GPU
  sprite-atlas textures never leak.
- `ArtGpuCache` maintains three bounded GPU texture LRUs (`384` minis, `128`
  thumbnails, `16` hero images) plus a bounded palette LRU (`528`) and calls
  `cx.drop_image(...)` on every eviction and entity release.
- `SpringLyricsElement` bundles `Spectral` (SIL OFL 1.1) static faces
  (`Regular`, `Medium`, `SemiBold`) with serif-first CJK system fallbacks,
  shapes each word's `ShapedLine` pair once per track load, and paints
  zero-reshape weight crossfades, subtle dark-mode optical glow, dynamic
  luminance, and vertical lift via cached glyphs.
- Global single-key shortcuts (`Space`, `F`, `Left`, `Right`) are suppressed
  whenever any `TextInput` holds focus.
- Layout code uses `crate::scale::px` and design units; measured `Pixels` come
  back through `crate::scale::design`. `gpui::px` would ignore the interface
  scale.
- A broken stream goes through `PlaybackResilience` (reconnect, start retry,
  auto-skip) before any toast; only `Internal` and `ServerUnreachable` failures
  are retried.
- Problem reports need `auto_report == Some(true)` or a click on `Report`.
- Every `FailureCode` and `LogEvent` constant declared here carries the `ui.`
  prefix.

## Failures

- `ui.window_open_failed`: GPUI host refused to create the application window.
- `ui.reports_unsupported`: this host cannot send problem reports.
- `ui.stream_fallback`: active lossless playback stalled and spliced to Opus 160.
