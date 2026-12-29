# Quesadilla runtime on Torero 1.9.1

## Baseline

At `22c1666` (Quesadilla 1.2.0, Torero 1.1.0), all 130 local tests passed
on Windows, as did formatting, Clippy, build and the RustSec audit. The
[validation run](https://github.com/Hydr46605/Quesadilla/actions/runs/52403081559)
also passed. No live bot or production server was used for this review.

Two operational risks remain despite the passing tests. A normal restart
replaces commands, even on secondary shards. The observer consumes every
activity to maintain a second server directory, but a full queue can drop
updates and leave that directory out of date.

## Decisions

1. Pin the published `torero` 1.9.1 crate. Keep the current command catalog,
   permission checks and announcement drafts. No second transport, database,
   WebRTC dependency or new user-facing chat commands in this increment.
2. No arguments and `--listen` both start the gateway without registration.
   `--register` replaces one nonempty catalog, optionally runs the existing
   global migration cleanup, then exits without connecting to the gateway.
   `--check` describes both paths without issuing requests. `--probe` remains
   a separate identity and READY check.
3. Configure workers and pending interactions per shard (defaults 8 and 64;
   ranges 1..64 and 1..1024 inclusive). Reject invalid settings before I/O.
   Keep Torero's deadline, reconnect and shutdown behavior.
4. Only observe READY for startup diagnostics. Torero filters activity before
   observer delivery and processes cache updates independently. Delete the
   app-owned directory. Log the READY count as a point-in-time sample only.
5. Let operators opt into Torero's per-shard server cache with a positive entry
   budget. Log its state separately from the number of visible servers; never
   interpret missing data as an empty server or a permission grant. A command
   must still validate the current server, person and channel when required.
6. Use Torero's content-free counters for periodic and final diagnostics.
   Do not expose data from one server to another through chat. Avoid detached
   tasks and omit credentials, IDs, message content and raw payloads from logs.

## Acceptance

Use synthetic CLI settings, HTTP mocks and loopback WebSockets. Check that
both listener modes skip writes even with cleanup configured, registration
exits without a gateway, invalid settings fail offline and reconnects retain
authorized drafts. Exercise cache refresh, missing state and worker counters
without contacting Matador. Repeat the baseline checks, update operator
instructions and record the incompatible startup change before release.
