# 0002. Tokio runtime for background work, bridged to GLib

- Status: accepted
- Date: 2026-10-22

## Context

Git, SQLite, filesystem scans and HTTP must never block the GTK main thread.
The spec asks for bounded concurrency, cancellation, and a single coherent
scheme rather than competing event loops. `reqwest` (Phase 4) requires Tokio.

## Decision

- The binary owns one multi-thread Tokio runtime with a fixed number of workers.
- Git is run via `tokio::process` (timeouts and kill-on-drop for cancellation).
- Blocking SQLite calls run via `spawn_blocking` on a controlled connection.
- `devledger_ui::bridge::BackgroundRunner` spawns work on Tokio and delivers
  the result to a closure on the GTK main context using a `oneshot` channel and
  `glib::spawn_future_local`. GTK code never runs off the main thread.

## Alternatives considered

- **std threads + worker pool:** no async runtime now, but `reqwest` forces
  Tokio later, leaving two schemes to maintain.
- **Run GTK inside Tokio / glib-only async:** competing event loops, harder to
  reason about.

## Consequences

- One mental model for all background work.
- Per-repository de-duplication and cancellation tokens are added with the
  first real use case, not speculatively.
