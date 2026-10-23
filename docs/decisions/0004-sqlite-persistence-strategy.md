# 0004. SQLite persistence: synchronous ports, single connection, hand-rolled migrations

- Status: accepted
- Date: 2026-10-23

## Context

The spec requires SQLite for application-owned data, migrations, foreign keys,
transactions, UTC timestamps, and a database layer that never blocks the GTK
thread. Domain and application code must not depend on SQLite.

## Decision

- **Ports are synchronous** (`ProjectStore`, `RepositoryStore`, `CheckoutStore`,
  `ProjectLinkStore`). `rusqlite` is blocking, so async ports would only wrap
  blocking code. The UI runs use cases on a worker thread (Tokio
  `spawn_blocking`, see ADR 0002), which keeps the application crate free of
  an async runtime and trivially testable.
- **One connection behind a mutex** (`SqliteStore`), WAL journal, foreign keys
  on, 5 s busy timeout. SQLite serialises writers anyway and the workload is
  small. A read pool can be added behind the same ports if profiling shows a
  need.
- **Bundled SQLite** (`rusqlite` feature `bundled`) for reproducible behaviour
  across distributions, CI and future Flatpak packaging.
- **Migrations** are embedded SQL files applied in order, one transaction each,
  tracked in `PRAGMA user_version`. A database from a newer version is refused.
  Released migrations are never edited. A migration crate was not justified for
  ~40 lines of logic.
- **Identifiers** are application-generated UUIDv7 stored as text; **timestamps**
  are UTC Unix milliseconds stored as integers; **checkout paths** are stored
  as BLOBs because Linux paths are not necessarily UTF-8.
- **Invariants live in both layers.** The application validates for friendly
  errors; the schema enforces them (composite foreign key making the primary
  repository a linked one, CHECK constraints, unique indexes). Operations that
  must clear dependents (unlinking, deleting a repository) do so in a single
  transaction.
- Tables are `STRICT`. The first migration contains only Phase 1 entities;
  journal, decision and next-action tables arrive with their features.

## Alternatives considered

- **Async ports:** extra ceremony with no concurrency benefit over `rusqlite`.
- **Connection pool (r2d2/deadpool):** premature for a single-user desktop app.
- **`rusqlite_migration` / `refinery`:** reasonable, but another dependency for
  trivial logic.
- **Integer autoincrement ids:** would require the database to assign ids
  before entities could be referenced, complicating the domain.

## Consequences

- Every UI call into persistence must go through the background runner.
- The `Mutex` serialises all database access; long queries block other stores.
  Keep queries short and indexed.
- Adding a column or table means appending a new migration file and bumping
  nothing else: `SCHEMA_VERSION` derives from the migration list.
