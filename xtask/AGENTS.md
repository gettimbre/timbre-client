# xtask

## Purpose

Repository quality gate (`cargo xtask check` and `cargo xtask commits`)
enforcing root allowlist, 400-line file ceiling, client tier dependency graph,
`deps.allow` ledger hygiene, crate `AGENTS.md` contracts, unique crate-prefixed
`FailureCode`/`LogEvent` declarations, banned phrases, ASCII source checks, and
conventional commit rules.

## Dependencies

- External (`deps.allow`): `ra-ap-rustc_lexer`, `serde_json`.
- Zero workspace crate dependencies.

## Invariants

- Every check is implemented as a pure function over pre-read workspace data so
  all checks are unit-tested without touching disk.
- Reports violations on stderr and exits non-zero without mutating tracked files.
- `tests/install_sh.rs` runs the root `install.sh` on Unix against stub `curl`
  and `uname` commands in a temp directory; it never touches the network.

## Failures

- Operational failures (missing `git`, `cargo`, or `committed` binary) print
  `error: <detail>` on stderr and exit non-zero.
