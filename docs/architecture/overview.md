# Architecture overview

DevLedger is a modular monolith: one process, no server, organised as a Cargo
workspace so that layer boundaries are enforced by the compiler.

```text
            +-----------+
            | devledger |   composition root (binary)
            +-----+-----+
          +-------+--------+
          v                v
  +---------------+  +--------------------------+
  | devledger-ui  |  | devledger-infrastructure |
  +-------+-------+  +------------+-------------+
          |                       |
          +-----------+-----------+
                      v
          +------------------------+
          | devledger-application  |   use cases + ports
          +-----------+------------+
                      v
          +------------------------+
          |    devledger-domain    |   pure business rules
          +------------------------+
```

## Rules

1. Dependencies point downward only. `domain` has no internal dependencies.
2. `application` declares ports (traits); `infrastructure` implements them;
   the binary wires them together.
3. Provider, database and process types never cross into `domain` or
   `application`; they are mapped at the infrastructure boundary.
4. GTK types never leave `devledger-ui`.

## Threading model

See [ADR 0002](../decisions/0002-background-execution.md). In short: one
bounded Tokio runtime for all background work; results return to the GTK main
context through `BackgroundRunner`.

## Persistence

See [ADR 0004](../decisions/0004-sqlite-persistence-strategy.md). Ports are
synchronous traits in `devledger-application::ports`; `SqliteStore` in
`devledger-infrastructure` implements all of them. The composition root builds
`AppServices` (project and repository use cases) and hands it to the UI.

## Where things will go

| Spec area | Crate / module (planned) |
|---|---|
| Projects, repositories, journal, ADRs | `domain` |
| Use cases (discover, sync, compare, record) | `application` |
| SQLite, Git CLI, GitHub, credentials, discovery | `infrastructure` |
| Navigation, views, Git graph widget | `ui` |
