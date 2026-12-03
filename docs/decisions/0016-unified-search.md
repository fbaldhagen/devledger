# 0016. Unified search

- Status: accepted
- Date: 2026-12-02

## Context

Spec §3.8 asks for responsive search across projects, repositories, journal
entries, decisions, tags and relevant metadata, without full-text indexing of
source files. Until now the journal and the decisions list filtered in memory,
and nothing searched across kinds. These were defaulted before the
slice began: a global entry point opened with `Ctrl+K`/`Ctrl+F` showing grouped
results; commit messages not indexed in this slice; activating a result
switches section and selects the item.

## Decision

### Index

- **SQLite FTS5**, which the bundled `rusqlite` build includes (a test fails
  if it ever does not). Migration 0008.
- **One external-content index per kind** (`search_projects`,
  `search_repositories`, `search_journal`, `search_decisions`,
  `search_actions`), each reading its text straight from its own table, so
  nothing is stored twice and the index cannot hold what the table does not.
  **Triggers** on insert, update (per indexed column) and delete keep each
  index in step, whoever writes the rows: services, the remote-sync SQL, tests.
  This was chosen over service-level indexing because the remote sync writes
  repositories with plain SQL in its own transaction; triggers cannot miss a
  path.
- Indexed: project name and description; repository name, owner, description,
  provider description and language; journal title, body and tags; all five
  decision texts and the title; next-action title and description. Not
  indexed: source files, diffs, commits, local paths.
- **Tokenizer** `unicode61 remove_diacritics 2`: case-insensitive, and
  "cafe" finds "café".
- **Journal tags** live in another table, so the store keeps them as one
  string in `journal_entries.tags_text`, written in the same statement as the
  entry (one reindex per save, no trigger per tag). Migration 0008 backfills it.
  The FTS column carries the same name, as external content requires.
- Each migration ends with FTS5's `rebuild`, so existing data is searchable on
  upgrade; `SearchService::rebuild` exposes the same repair.

### Query

- `SearchQuery` (application layer) reduces what was typed to at most 8 words
  of at most 64 characters, dropping anything with no letter or digit.
  The store turns each word into a **quoted phrase with a prefix star**
  (`"word"*`) and requires all of them. Quotes are doubled. So no input can
  act as an FTS5 operator, column filter or syntax: `NEAR`, `AND`, `name:`,
  `*`, `-` and stray quotes are only words. A malformed expression, should one
  ever slip through, finds nothing instead of failing.
- **Ranking:** `bm25` with titles weighted well above bodies, **within a
  kind**. Ranks of different kinds are not comparable, so results are grouped
  by kind in a fixed order, best first within each, 8 per kind.
- A hit carries a title, a short qualifier (ADR number, repository owner,
  "Archived", "Done"), a one-line snippet (dropped if it only repeats the
  title) and where it opens. A **next action opens the most specific thing it
  belongs to**: decision, else journal entry, else project; one linked to
  nothing is listed but cannot be opened, and says so.

### UI

- **A palette window** (`ui/src/search_palette.rs`): search box, grouped
  results, Up/Down to move (skipping results that cannot be opened), Enter or
  click to go, Escape to close. Opened by `Ctrl+K`, `Ctrl+F`, or the
  "Search…" button above the sidebar. Pure wording and movement logic is in
  `ui/src/search.rs`.
- **Navigation:** the window maps a result to a section and calls the view's
  `focus`: it clears the view's search box and filters so nothing hides the
  item, selects it, and scrolls it into view once. Projects shows archived
  ones if that is where the project turns out to be. Journal and Decisions
  **refuse while an entry is being edited** and say so; nothing typed is lost.
- Palette rather than an inline header box: the window has no header bar, and
  an inline entry with a results popover has well-known focus problems.

### Deliberately not done

- **The journal's and the decisions' in-list search boxes still filter in
  memory.** The plan had them use the index. They already match title, body,
  tags and every decision text, case-insensitively; switching them means
  asynchronous filtering inside two views that cannot be click-tested in this
  environment, for no change in what they find (only ranking and accent
  folding). The global palette is where the index shows. Revisit once the
  views can be exercised on Mint.
- **Commit messages are not indexed** (own slice: needs bounded, incremental
  Git reads and cache invalidation).
- No search history, saved searches, phrase or column syntax.

## Consequences

- Every write to an indexed column pays for one index update; a journal save
  reindexes the entry's body (up to 1 MiB) once.
- Index size is roughly the size of the indexed text; there is no pruning.
- Triggers are part of the schema: a migration that renames an indexed column
  must recreate its trigger and index.
- `tags_text` is denormalised and written only by `SqliteStore`; a raw write
  to `journal_tags` alone would leave tag search stale until the entry is next
  saved or `rebuild` runs (and `rebuild` does not recompute `tags_text`).

## Alternatives considered

- **One combined index with a kind column.** Needs a mapping table from text
  ids to rowids, and a trigger that knows each table's shape anyway. Per-kind
  external-content tables are the documented pattern and need no mapping.
- **Service-level indexing.** Misses writers such as the remote sync.
- **`LIKE` queries.** No ranking, no prefix speed, no accent folding.
- **An inline header search box with a results popover.** See UI above.
