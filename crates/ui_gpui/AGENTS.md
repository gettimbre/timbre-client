# timbre-ui-gpui

## Purpose

Tier-2 pure GPUI desktop presentation crate implementing custom animated
elements (`AmbientGradientElement`, `MatrixSphereElement`,
`SpringLyricsElement`, `ScrubberElement`), monochrome and Aura visual tokens,
the backend-decoupled `AppHost` port, and the desktop application shell
(`TimbreApp`) alongside the feature-gated rendering spike.

## Dependencies

- Workspace: `timbre-client-kernel`, `timbre-client-core`,
  `timbre-edge-audio-desktop`, `timbre-edge-audio-dsp`, `timbre-edge-palette`,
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
- `SpringLyricsElement` shapes each word's `ShapedLine` once per track load and
  paints dynamic luminance and vertical lift via cached glyphs.
- Global single-key shortcuts (`Space`, `F`, `Left`, `Right`) are suppressed
  whenever any `TextInput` holds focus.
- Every `FailureCode` and `LogEvent` constant declared here carries the `ui.`
  prefix.

## Failures

- `ui.window_open_failed`: GPUI host refused to create the application window.
- `ui.stream_fallback`: active lossless playback stalled and spliced to Opus 160.
