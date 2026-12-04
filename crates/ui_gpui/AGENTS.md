# timbre-ui-gpui

## Purpose

Tier-2 pure GPUI desktop presentation crate implementing zero-rebuild Round 5
custom elements (`AmbientGradientElement`, `MatrixSphereElement`,
`SpringLyricsElement`, `ScrubberElement`), monochrome chrome tokens, and the
interactive desktop rendering spike.

## Dependencies

- Workspace: `timbre-client-kernel`, `timbre-client-core`.
- External (`deps.allow`): `gpui`, `image`.

## Invariants

- Continuous animations run exclusively inside custom `Element::paint` via
  `window.request_animation_frame()` and `window.with_element_state(...)`,
  reading `Arc<PlaybackClock>` with zero per-frame `Entity::notify()` rebuilds.
- `AmbientGradientElement` throttles `160x100` CPU updates to ~30 Hz and calls
  `window.drop_image(...)` whenever replacing a cached `RenderImage` so GPU
  sprite-atlas textures never leak.
- `SpringLyricsElement` shapes each word's `ShapedLine` once per track load and
  paints dynamic luminance and vertical lift via cached glyphs.
- Every `FailureCode` and `LogEvent` constant declared here carries the `ui.`
  prefix.

## Failures

- `ui.window_open_failed`: GPUI host refused to create the application window.
