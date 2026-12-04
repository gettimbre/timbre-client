# timbre-edge-palette

## Purpose

Tier-1 deterministic cover artwork palette extractor and architectural cover
placeholder generator for Round 5 `Song` theme backgrounds and missing artwork
slots.

## Dependencies

- Workspace: `timbre-client-kernel`.
- External (`deps.allow`): `image` (`jpeg`, `png`, `webp` features).

## Invariants

- `extract_smoked_palette` decodes encoded image bytes, downsamples to `24x24`,
  and derives three deterministic dark-smoked `Rgb` stops without ever panicking
  on corrupt or empty input.
- Base stop relative luminance is strictly clamped to `<= 0.14` and saturation
  is capped so `Song` backgrounds remain obsidian-anchored and never neon.
- `fallback_palette_for_album` and `placeholder_for_album` derive deterministic
  per-album colors from `album_id` so missing covers never recycle art from
  other albums.
- Zero `unsafe`, zero panics outside tests, zero non-deterministic hashing.

## Failures

- Invalid, unsupported, or empty image payloads return `None` from
  `extract_smoked_palette`; callers fall back to `fallback_palette_for_album`.
