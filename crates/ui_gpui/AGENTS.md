# timbre-ui-gpui

## Purpose

Tier-2 pure GPUI desktop presentation crate implementing zero-rebuild Round 5
custom elements (`AmbientGradientElement`, `MatrixSphereElement`,
`SpringLyricsElement`, `ScrubberElement`), monochrome chrome tokens, the
backend-decoupled `AppHost` port, and the full Round 5 desktop application
shell (`TimbreApp`) alongside the rendering spike.

## Dependencies

- Workspace: `timbre-client-kernel`, `timbre-client-core`,
  `timbre-edge-audio-desktop`, `timbre-edge-audio-dsp`, `timbre-edge-palette`.
- Must NOT depend on `crates/backends/*`.
- External (`deps.allow`): `gpui`, `image`.

## Invariants

- Continuous animations run exclusively inside custom `Element::paint` via
  `window.request_animation_frame()` and `window.with_element_state(...)`,
  reading `Arc<PlaybackClock>` with zero per-frame `Entity::notify()` rebuilds.
- `AmbientGradientElement` throttles `160x100` CPU updates to ~30 Hz and calls
  `window.drop_image(...)` whenever replacing a cached `RenderImage` so GPU
  sprite-atlas textures never leak.
- `ArtGpuCache` maintains two separate bounded LRUs (`256` thumbnails, `16`
  hero images) and calls `cx.drop_image(...)` on every eviction and entity
  release.
- `SpringLyricsElement` shapes each word's `ShapedLine` once per track load and
  paints dynamic luminance and vertical lift via cached glyphs.
- Global single-key shortcuts (`Space`, `F`, `Left`, `Right`) are suppressed
  whenever any `TextInput` holds focus.
- Every `FailureCode` and `LogEvent` constant declared here carries the `ui.`
  prefix.

## Failures

- `ui.window_open_failed`: GPUI host refused to create the application window.
- `ui.stream_fallback`: active lossless playback stalled and spliced to Opus 160.
