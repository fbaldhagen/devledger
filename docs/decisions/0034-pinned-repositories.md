# 0034 — Pinned repositories

- Status: accepted
- Date: 2026-12-16
- Amends: 0012

## Context

The Repositories list is long (every repository the account can see), and the
repositories a person works in daily are not first alphabetically (backlog R1,
T6). Later slices want the same notion: the Git Explorer's start page (G1) and
"pinned only" for the Overview's recent commits (ADR 0030).

## Decision

1. **A nullable column on `repositories`**, `pinned_at INTEGER` (UTC Unix ms),
   migration `0011`. `NULL` = not pinned. A separate table was rejected: pins are
   per installation, not per GitHub account, so there is nothing for it to key on.
2. **The pin is not part of an ordinary write.** `insert_repository`,
   `update_repository` and the remote refresh's `apply_listing` do not write
   `pinned_at`; only the new port method `set_repository_pinned(id, Option<time>)`
   does. So a record read before the person pinned it, a discovery pass, or a
   complete refresh can never clear a pin, and a repository the refresh adds is
   always unpinned. This is by construction, not by the planner remembering to
   copy a field, and is covered by tests that write back a stale record and apply
   a listing (both fail if the update statement also wrote the column).
3. **Pinning is not an edit.** `updated_at` does not move; pinning a pinned
   repository (or unpinning an unpinned one) changes nothing and keeps the
   original time. `RepositoryService::set_pinned(id, bool)`.
4. **Domain:** `Repository.pinned_at: Option<Timestamp>`, `is_pinned()`.
5. **UI.** A **Pin / Unpin** button under the repository's title in the detail
   pane; pinned repositories show **★** before the name in the list and sort
   **first whatever the sort order** (`Sort::Name` or `Sort::RecentPush` then orders
   inside each group); a **Pinned** choice in the list's first drop-down shows only
   those. After a change the list is read again and the selection is kept. Pure
   rules in `inventory.rs` (`apply`, `Scope::Pinned`, `row_title`,
   `pin_button_label`).

## Not done

- **No star button in the list row itself.** `MasterList` rows are title +
  subtitle; a widget in the row would change the component every view uses. The
  star in the title shows the state; the toggle is in the detail pane.
- No context menu or keyboard shortcut for pinning (§10.4 lists context menus).
- Pins are not exported (the Markdown export does not list repositories' state).
- Pinned projects are not built; the column could be copied to `projects` if wanted.
- The Overview's recent-commit sources do not offer "pinned only" yet, and the
  Git Explorer does not use pins yet (slice 33).

## Consequences

- Schema version is **11**. A slice 30 database upgrades by `ALTER TABLE`; a test
  rewinds a database to version 10 and opens it.
- Migration tests that rewind an older version by dropping a column must also drop
  the columns of every later migration, or the way back up adds them twice (the
  slice 30 upgrade test needed this).
