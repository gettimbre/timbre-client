# timbre-desktop

## Purpose

Thin desktop binary composition root launching the GPUI application shell on
Windows, macOS, and Linux.

## Dependencies

- Workspace: `timbre-ui-gpui`.
- Zero direct external dependencies.

## Invariants

- Contains no business logic, rendering code, or direct external crate imports;
  delegates execution to `timbre_ui_gpui`.
- Must build cleanly on Windows with `cargo build -p timbre-desktop --locked`.

## Failures

- Startup errors propagate from `timbre-ui-gpui` and future backend composition
  wiring rather than panicking in `main`.
