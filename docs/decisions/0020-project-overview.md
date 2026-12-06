# 0020. The per-project Overview

- Status: accepted
- Date: 2026-12-06

## Context

ADR 0019 built the global Overview and left the per-project version for the
next slice (spec §3.1: "access relevant journal entries, decisions, and next
actions from the project view"; §3.7: "global overview and project-specific
views"). The defaults recorded in the hand-off were used: the same sections as
the global page, live status read when the view is shown, never in the
background. No migration was needed.

## Decision

### It is the global Overview, narrowed, not a second implementation

`OverviewService::stored_for_project(project)` returns the same
`StoredOverview` the global page uses, holding only what belongs to the project.
Every pure rule and wording function in `ui/src/overview.rs`
(`attention_rows`, `follow_up_rows`, `recent_note_rows`, `commit_rows`, …) and
`overview::concerns` are reused unchanged, as is `recent_commits` (it only asks
for history of the checkouts in the value it is given). The widget builders
shared with the page (`attention_row_widget`, `items_section`, `clickable`, …)
moved to `pub(super)` free functions in `views/overview.rs`.

What belongs to a project:

| Item | Rule |
|---|---|
| Repositories, checkouts | Those whose repository is linked to the project (every checkout of a linked repository). |
| Next actions | `ActionScope::Project`, open ones only. |
| Journal notes and follow-ups | Entries naming the project, **or** naming a repository linked to it. |
| Decisions | The project's own (a decision always has one project). |

The second rule for notes is deliberate. "Link a Note to This Commit…" fills in
the repository but not the project, so a note written from the Git Explorer
would otherwise never appear on its project. A repository linked to two
projects therefore serves both, and an entry is counted once. Unlinking a
repository takes its notes out of the project's list; nothing is deleted.

Archived projects have an Overview, and their links are used (the global page
ignores the links of archived projects; here the person asked for that project).
A project that does not exist fails with `NotFound`.

### Scoping is done by the database

Three store methods were added rather than filtering in memory:
`JournalStore::list_recent_entries_in_project`, `list_open_follow_ups_in_project`
and `DecisionStore::list_recent_decisions_in_project`. They read no bodies or
texts, are bounded by `limit`, and use the existing indexes on
`journal_entries(project_id)`, `(repository_id)` and
`project_repositories(repository_id)`. The unscoped methods are unchanged.

### On screen

`views/project_overview.rs` (`ProjectOverviewPanel`) sits in the project detail
between the repositories and the Next actions checklist, which already lists
the project's actions in full, so the panel only *counts* them in its summary
line ("2 open next actions · 1 open follow-up"; a full follow-up list reads
"more than 8"). Sections: Local repositories (live), Journal follow-ups, Recent
notes, Recent decisions (stored), Recent commits (live). Titles are one size
smaller than on the full page because the pane is narrow.

- Selecting a project (or entering Projects with one selected) reads its
  checkouts again; selecting another project, or none, aborts the Git processes
  of the previous reading and bumps a generation counter so stale results are
  dropped (the same pattern as the other views).
- A project with no local checkout says "None of this project's repositories has
  a local checkout." and labels both live sections "Live · nothing to read"
  instead of claiming something was read.
- GitHub cached data is **not** repeated here: it is account-wide, and the
  repository rows above already carry their provider facts.
- Clicking a checkout or commit opens the Git Explorer; clicking a note,
  follow-up or decision goes where search would (the Journal and Decisions
  refuse, with a banner, while something is being edited).

## Consequences

- Entering Projects with a project selected starts one Git process per checkout
  of that project (bounded by `STATUS_CONCURRENCY`). Not measured with a
  project holding dozens of checkouts.
- The notes rule means a note naming only a repository shows on every project
  that links it. That is a feature of the data model (a repository may belong to
  several projects), not an error.
- There is still no list of *all* open next actions beyond the first eight on
  the global page.

## Alternatives considered

- **Filter the global `StoredOverview` in memory.** Reads every note and decision
  summary to show five; rejected for the same reason ADR 0019 rejected loading
  bodies.
- **Project id only for notes.** Simpler, but hides notes created from the Git
  Explorer (above).
- **Repeat the Next actions list in the panel.** Duplicates the checklist
  directly below it and offers two places to edit the same thing.
