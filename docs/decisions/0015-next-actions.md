# 0015. Next actions

- Status: accepted
- Date: 2026-12-01

## Context

Phase 5 continues with next actions (spec §3.7, §7.1): small things still to
do, so the user can see "where work stopped and what should happen next". The
spec gives a `NextAction` a title and description, a status, created/updated
times and *optional* project, repository, journal or decision associations,
and says the project view and the overview should surface outstanding ones.
Kanban is explicitly a later feature (§3.9), so this must not grow into task
management.

The user chose these defaults before the slice began: actions live on the
project view plus buttons on the journal and decision readers, with no new
sidebar section; the project is optional; statuses are just open and done;
completed actions are hidden behind a "Show completed" toggle.

## Decision

### Data

- **`NextAction`** (domain, module `next_actions`): `ActionTitle` (one line,
  1–200 characters, like the journal's and decisions' titles), a **plain-text**
  description (≤ 16 KiB, no NUL; not Markdown, so there is nothing to render
  or sanitise), optional project, repository, journal entry and decision, and
  created/updated times.
- **Status is derived, not stored.** An action has `completed_at:
  Option<Timestamp>`; it is done exactly when that is `Some`. "Done without a
  completion time" or the reverse cannot be represented, and the database has
  no status column that could disagree. `ActionStatus` exists for input and
  for display. Statuses are open and done; "blocked" was declined.
- `revise` follows the journal's and decisions' semantics: untouched on error,
  `updated_at` moves only on a real change. In addition, finishing stamps
  `completed_at`, reopening clears it, and saving a done action again keeps
  its **original** completion time.
- Deleting a project, repository, journal entry or decision **keeps the
  action** and drops the link (`ON DELETE SET NULL`), as for the journal.

### Rule that needs the store

- A decision always belongs to a project, and a project is fixed for a
  decision's life. So an action linked to a decision is **in that decision's
  project**: `NextActionService` fills in a missing project and refuses a
  different one (`NextActionError::DecisionInOtherProject`), on create and on
  update. The store port gained `decision_project` for this.
- **No such rule for journal entries.** An entry can be moved between
  projects freely, so a strict rule would make an old action uneditable after
  the move. An action's project is its own.

### Ordering

Open actions come first, **oldest first**, so a checklist does not reshuffle
when an item is edited; done actions follow, most recently completed first.
The order is part of the `NextActionStore` contract and is implemented in SQL
and in the in-memory fake.

### Listing

`ActionScope` (all, project, repository, journal entry, decision) selects
what a view needs. Volumes are small (one person's to-do list), so the UI
loads a scope whole and filters completed ones in memory.

### UI

- One shared component, `views/next_actions.rs` (`NextActionsPanel`), shows a
  header ("2 open · 1 done", "Show completed", "New Next Action…") and a
  checklist with a done box, Edit and Delete (with confirmation) per row.
  A view tells it the scope and the links a new action starts with.
- It is embedded in the **project detail**, the **journal reader** and the
  **decision reader**. Every action is therefore reachable from at least the
  entry or decision it came from, even when it has no project. In a reader the
  panel sits in a scroller capped at 220 px so the note or decision keeps the
  room.
- The create/edit form asks only for a title and optional details. Links come
  from where the action was created and are kept on edit. A repository can be
  stored (domain, database) but has no picker yet; the project view does not
  list repository-scoped actions separately.
- Pure wording and filtering live in `ui/src/actions.rs` and are unit-tested.

## Consequences

- Phase 6's overview can count open actions per project with one query
  (`idx_actions_open`, `idx_actions_project`) without new tables.
- Unified search (next slice) will index titles and descriptions.
- The checklist reloads its scope after every change; there is no optimistic
  update, so a failed toggle visibly reverts.
- No due dates, priorities or ordering by hand: that is Kanban's territory.
- A done action cannot lose its project by deleting the project and still be
  found from the project view; it remains reachable from its entry or decision,
  and (later) from search.
- Migration 0007 adds `next_actions` only; nothing existing changes.
