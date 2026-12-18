# timbre-edge-diagnostics

## Purpose

Tier-1 crash and problem reporting: size-limited rotating log files
(`RotatingFile`), the in-memory log tail (`LogRing`), redacted problem reports
(`ProblemReport`), `pending-crash-*.json` files written by the panic hook, and
the optional telemetry endpoint.

## Dependencies

- `timbre-client-kernel` (`Redactor`, `PlaybackIncident`), `timbre-edge-http`
- External crates listed in `deps.allow`: `http`, `serde`, `serde_json`, `url`.

## Invariants

- `ProblemReport` can only be built through constructors that redact every free
  text field, so a stored or sent report never holds a raw value.
- Nothing here decides to send: the host checks the user's consent, the
  `ReportGate` of `timbre-client-core`, and then calls `post_report`.
- The telemetry endpoint must be `https` and gets no credential header.
- At most 10 crash files are kept; unreadable ones are deleted.
- Log and crash files are readable by their owner only on Unix.

## Failures

- `diagnostics.bad_telemetry_url`: `TIMBRE_TELEMETRY_URL` is not an `https` URL.
- `diagnostics.report_refused`: the telemetry endpoint answered without a 2xx.
