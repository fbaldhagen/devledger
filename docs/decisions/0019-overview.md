# 0019. The Overview

- Status: accepted
- Date: 2026-12-05

## Context

Spec §3.7 asks for a page that tells a person, on opening the application,
where their work stands: local changes, branches ahead of or behind their
upstream, synchronisation status, recent notes and decisions, outstanding next
actions, and recent commits. It must keep live local observations, cached
provider data and current remote state apart, and must never present stale data
as current. Until now Overview was a "coming soon" page.

Decisions made before the slice began: the global page first (a per-project
version is the next slice); "needs attention" means dirty, ahead, behind,
diverged, unreadable, no upstream, open follow-ups and open next actions; live
status is read when the page is shown and on F5, never in the background.
No migration was needed.

## Decision

### Three kinds of information, each labelled

| Kind | Where it comes from | Label on the page |
|---|---|---|
| Live | Git, read when the page is shown or refreshed | "Live · read 21:15" (latest reading) |
| Cached | `remote_sync_state`, written by the last GitHub refresh | "Cached · Last refreshed …", flagged when older than 24 hours |
| Stored | DevLedger's own database (notes, decisions, actions) | "Stored here" |

The Overview never contacts GitHub. Ahead/behind counts compare with the
remote-tracking ref *as last fetched*, and the page says so once under the
heading. GitHub data older than a day (`STALE_AFTER_MS`, exactly 24 h is still
fresh) carries "may be out of date" and the warning colour; a refresh that
failed stays a warning however recent the data is.

### What deserves attention

`overview::concerns(&CheckoutObservation) -> Vec<Concern>` is pure and returns
the reasons most urgent first. States are never merged (spec §3.3): uncommitted
changes (counts kept per kind), commits ahead, commits behind, divergence, a
vanished upstream, a detached HEAD, a missing upstream and conflicts are
separate concerns, so a dirty tree is not reported as "ahead" and vice versa.

- **Problem:** the checkout cannot be read (missing folder, not a repository,
  inaccessible, Git failed), conflicts, an unfinished merge/rebase/cherry-pick/
  revert/bisect.
- **Attention:** diverged, behind, ahead, uncommitted changes, upstream gone,
  detached HEAD.
- **Notice:** a branch with commits and no upstream, saying whether any remote
  exists ("No remote configured") so a local-only repository is not mistaken
  for a tracking problem.
- A repository with no commits yet is not asked for an upstream.
- A clean checkout in step with its upstream is not listed at all. Rows are
  ordered by urgency, then by name ignoring case.

### Loading in stages, off the GTK thread

1. `OverviewService::stored()` (synchronous SQLite, one `UiContext::call`)
   returns projects, repositories, checkouts, links of active projects, every
   open next action, open follow-ups, recent notes, recent decisions and the
   sync state. The page draws at once and works offline.
2. `StatusService::observe` reads each checkout live (existing bounded
   concurrency). The attention list fills in.
3. `OverviewService::recent_commits` asks the readable checkouts for their
   newest commits. Each costs a Git process, so it is bounded: at most 40
   checkouts (those of repositories in an active project first), 3 commits
   each, 4 processes at a time, 12 commits shown. What was left out or could
   not be read is stated under the list.

Steps 2 and 3 are one cancellable task: a new refresh, or the stale-result
generation counter, drops the older one, which kills its Git processes. A
checkout removed since the page loaded is ignored.

### Cheap queries for the stored lists

The Overview must not read note bodies or decision texts. Three read-only
queries were added: `JournalStore::list_recent_entries(limit)`,
`JournalStore::list_open_follow_ups(limit)` and
`DecisionStore::list_recent_decisions(limit)` (a new `RecentDecision` carrying
the existing `DecisionSummary` plus `updated_at`). The follow-up list reads one
more than it shows, which is how "there are more" is known without counting.
Next actions are read whole and filtered to open in memory (they are small);
the page lists the oldest eight and says how many are not shown.

### Navigation

Rows reuse the window's existing callbacks: a checkout or commit opens the Git
Explorer on that checkout; notes, decisions and actions go through
`search_navigation`, including its refusal while an entry is being edited. An
action leads to its decision, else its note, else its project, else its
repository (the same order as search).

### Empty and failure states

Nothing registered and nothing stored shows a "Nothing here yet" page. A failed
stored load shows the standard error page with Try Again. Sections have their own
empty sentences. The placeholder page module was removed; no section is a
placeholder any more.

### Start page

The window now opens on the Overview instead of Projects, so the first thing
seen is the state of the work (the Phase 6 completion criterion). The cost is one
Git reading per checkout at launch. `START_SECTION` in `window.rs` is the
one-line revert.

## Consequences

- No schema change (version stays 8).
- The Overview is only as current as the moment it was read; F5 or the Refresh
  button re-reads everything. There is no background polling.
- Recent commits come from at most 40 checkouts. With more checkouts than that,
  repositories outside any project may not appear; the page says how many were
  left out.
- `journal_entries(follow_up)` and `(updated_at)` have no index; the two queries
  scan the table. Not measured with thousands of entries.
- Not done: the per-project Overview, a global list of all open actions beyond
  the first eight, snoozing or dismissing items, and a "fetch all" action.
