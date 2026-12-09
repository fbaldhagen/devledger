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

## Git and discovery

See [ADR 0006](../decisions/0006-git-adapter-and-discovery.md). `GitClient`
(async port) is implemented by `GitCli`; `RepositoryScanner` (blocking port)
by `FsScanner`. `DiscoveryService` orchestrates both with the stores.

## History and the commit graph

See [ADR 0008](../decisions/0008-history-reading-and-graph-layout.md).
`GitHistory` (async port) is implemented by `GitCli`; `HistoryService` pages
and validates; `CommitGraph`/`GraphLayout` in the domain turn commits into
drawable rows.

## Credentials and GitHub

See [ADR 0010](../decisions/0010-credentials-and-github-sign-in.md).
`CredentialStore` (keyring or memory-only) and `GitHubAuthApi` (HTTPS client)
are application ports; `GitHubAccountService` verifies tokens before storing them.

## Git Explorer UI

See [ADR 0009](../decisions/0009-git-explorer-ui.md). `CommitList` is a
virtualised drawing surface; what it draws is decided by pure, tested
modules (`geometry`, `palette`, `text`).

## Journal

See [ADR 0013](../decisions/0013-engineering-journal.md). `JournalEntry` and its
validated fields are domain types; `JournalService` (synchronous, over SQLite)
creates, revises, deletes and lists them; `ui/src/markdown.rs` turns Markdown
into a safe, GTK-free document that `markdown_view.rs` draws.

## Decisions

See [ADR 0014](../decisions/0014-architectural-decision-records.md). `Decision`
(domain) has a required, fixed project and a per-project number that is never
reused. `DecisionService` (synchronous, over SQLite) additionally checks that a
named replacement exists, shares the project and does not form a circle.
Deleting a journal entry or a repository never deletes a decision; only the
link goes away.

## Next actions

See [ADR 0015](../decisions/0015-next-actions.md). `NextAction` (domain) is a
short title, a plain-text description and optional project, repository,
journal-entry and decision links; "done" is derived from `completed_at`.
`NextActionService` (synchronous, over SQLite) keeps an action and its decision
in one project. The UI shows one shared checklist panel
(`ui/src/views/next_actions.rs`) on the project, journal and decision readers.

## Search

See [ADR 0016](../decisions/0016-unified-search.md). Migration 0008 adds one
external-content FTS5 index per kind (projects, repositories, journal entries,
decisions, next actions) kept current by triggers. `SearchQuery` reduces typed
text to plain words; `SqliteStore` implements `SearchStore` by quoting each
word as a prefix phrase, so no input acts as FTS5 syntax. Results are grouped
by kind. The UI is a palette window (`Ctrl+K`/`Ctrl+F`) whose results are
opened through each view's `focus`.

## Export and backup

See [ADR 0017](../decisions/0017-export-and-backup.md). `ExportStore::snapshot`
reads every note in one transaction; `application/src/export` turns the
snapshot into the files of an export (Markdown plus `manifest.json`) without
touching the disk; `FilesystemExporter` writes them into a new, owner-only
folder and never reuses a name. `SqliteStore` implements `DatabaseBackup` with
SQLite's online-backup API and verifies the copy before moving it into place.
Both are offered in Settings and run off the GTK thread.

## Links between notes and the rest of the app

See [ADR 0018](../decisions/0018-links-between-notes-and-the-rest-of-the-app.md).
Two read-only store queries (`list_decisions_linking`, `list_entries_for_commit`)
feed the Journal reader ("mentioned in decisions") and the Git Explorer's commit
pane ("notes about this commit", "Link a Note to This Commit…"). The views reach
each other only through callbacks the window supplies. Next actions can name a
repository: a repository detail page lists them and the action forms offer a
repository drop-down when a project is known.

## Overview

See [ADR 0019](../decisions/0019-overview.md). `application/src/overview`
holds the pure attention rules (`concerns`) and `OverviewService`, which reads
the stored lists in one call and, separately, recent commits from a bounded set
of checkouts. The UI draws the stored part at once, reads checkouts live
through `StatusService`, and labels every section live, cached or stored.
Nothing is read in the background.

## GitHub

See [ADR 0010](../decisions/0010-credentials-and-github-sign-in.md) (sign-in and
credentials) and [ADR 0011](../decisions/0011-github-repository-listing.md)
(repository listing), [ADR 0012](../decisions/0012-remote-inventory-and-fetch.md)
(inventory, refresh policy and fetch). `GitHubAuthApi`, `GitHubApi` and `GitFetch`
are async ports;
`GitHubAuthClient` and `GitHubRestClient` implement them and share one hardened
HTTP setup (`infrastructure/github/http.rs`).

## Live status

See [ADR 0007](../decisions/0007-discovery-and-status-ux.md). `StatusService`
observes checkouts on demand; results are stamped and never persisted.

## UI

See [ADR 0005](../decisions/0005-ui-structure-and-patterns.md): sidebar +
stack navigation, a generic searchable `MasterList`, a four-state `StateStack`
for every data region, and a single `UiContext::call` path for background work.

## Where things will go

| Spec area | Crate / module (planned) |
|---|---|
| Projects, repositories, journal, ADRs | `domain` |
| Use cases (discover, sync, compare, record) | `application` |
| SQLite, Git CLI, GitHub, credentials, discovery | `infrastructure` |
| Navigation, views, Git graph widget | `ui` |

## Back and forward

See [ADR 0024](../decisions/0024-back-and-forward.md). `ui/src/navigator.rs`
keeps a bounded history of places (a section, or one item reached by search or
a link). The window records the sidebar's section changes and every jump to an
item, and replays a place through the same code a search result uses. A step
that a view refuses (something is being edited) leaves the position unchanged.
The logic has no widgets and is unit-tested.

## Kanban boards

See [ADR 0025](../decisions/0025-kanban-boards.md). `domain/src/kanban/` has
`Column`, `Task` and their validated fields; `application/src/kanban/` has
`KanbanService` (rules: unique column names, at most 12 columns, no deleting a
non-empty or last column, same-project moves and decisions) and the pure
`place` function every move uses; `ports/kanban_store.rs` is the port (order is
its contract) and `infrastructure/src/persistence/kanban.rs` the SQLite
adapter (migration 0009). `ui/src/board.rs` is the pure presentation logic
(move options, link labels, task-form drop-downs); `ui/src/views/board.rs` is
the view.

Drag and drop and the card styling are in [ADR 0026](../decisions/0026-board-drag-and-drop-and-cards.md): `ui/src/style.rs` is the stylesheet, `board::drop_index` / `drop_at_end` / `edge_scroll_delta` are the pure rules, and the drag and drop wiring is in `ui/src/views/board.rs`.
