# 0014. Architectural decision records

- Status: accepted
- Date: 2026-11-30

## Context

Phase 5 continues with ADRs (spec §3.6, §7.1): consequential engineering
decisions kept with their context, rationale, alternatives and consequences.
They are distinct from journal entries (ADR 0013): structured, with a status,
and tied to a project. The spec's data model gives an ADR a *project
association* where the journal's is optional, and says they link to journal
entries and are reachable from project views.

## Decision

### Data

- **`Decision`** (domain, module `decisions`): a title, five Markdown texts
  (`TextField`: context, decision, rationale, alternatives, consequences),
  a status, a **required project**, an optional repository, an optional
  *superseded-by* decision, a list of related journal entries, a running
  **number** and created/changed times. Only the title and the project are
  required; a proposed ADR may start as one sentence of context.
- **Status** is proposed / accepted / superseded / deprecated. Any status may
  follow any other. The one rule tying status to data: **naming a replacement
  requires `Superseded`** (and a decision cannot replace itself). Superseded
  *without* a named replacement is allowed: the replacement may live elsewhere.
- **The project is fixed for the decision's whole life.** `revise` refuses a
  different project (`ProjectCannotChange`) and the store never writes
  `project_id` or `number` on update. Moving a decision would make its number
  meaningless. The editor shows the project read-only when editing.
- **Numbers** are a per-project running count ("ADR 7"), assigned at creation,
  **never reused**, even after the decision is deleted. A separate
  `decision_counters` table records the highest number a project has used, so
  deleting the newest decision does not free its number. Numbers mean nothing
  across projects, so the list's second line always names the project.
- **Allocation without reserving.** `DecisionStore::next_decision_number`
  reads the counter; `insert_decision` re-checks inside its transaction that
  the number is still the next one and fails with `Conflict` if not. A failed
  validation or insert therefore never burns a number, and no closure or
  callback crosses the port. With one person and one window a conflict is
  practically unreachable; the check keeps it correct anyway.
- Validation mirrors the journal: `DecisionTitle` (one line, ≤ 200 chars),
  each text ≤ 256 KiB with no NUL and `\n` line endings, ≤ 50 related entries
  (duplicates collapse, order kept). `create`/`revise` follow the journal's
  semantics: **`revise` leaves the decision untouched on error** and moves
  `updated_at` **only on a real change** (every field is compared; a test
  changes each one alone).

### Rules that need the store (application layer)

`DecisionService` additionally checks a named replacement: it **must exist**,
**belong to the same project**, and **not lead back** to the decision it
replaces (the chain is followed, bounded at 1,000 hops, so a circle of any
length is refused). The database cannot express "same project" or "no cycle",
so these live in the service and are tested there, including on *create*.

### Migration 0006

`architectural_decisions`, `decision_counters`, `decision_journal_links`.
`CHECK`s repeat the domain's limits and the status rule (`superseded_by` only
with `superseded`; never itself); `UNIQUE (project_id, number)`.

| Link | On delete |
|---|---|
| decision → project | **RESTRICT**. Projects are archived, never deleted, so no code path hits this today; if one is added it will be refused while decisions exist rather than silently take the reasoning with it. |
| decision → repository | SET NULL (optional context, like the journal) |
| decision → superseded-by | SET NULL: the old decision stays *superseded*, just without the link |
| link → decision / journal entry | CASCADE: deleting either side removes only the link; **the other is kept** |

A decision, its links and its counter are written in one transaction.

### The view

Decisions section (`Ctrl+6`): a list with search and filters (project, status),
a reading pane, and an editor, reusing the journal's patterns: the list is
disabled while editing, `Ctrl+S` saves, a changed editor asks before
discarding, a rule-breaking save stays in the editor with a plain message that
clears on edit, deleting asks first.

- The reader shows the five texts as safe Markdown (ADR 0013), skipping empty
  ones, plus metadata (status, project, repository, replacement) and the titles
  of related journal entries.
- The editor stacks the five texts as multi-line boxes with **one shared
  Preview toggle**. *Replaced by* appears only when the status is Superseded
  and offers only the same project's other decisions. Related entries are added
  from a searchable menu and removed with a button; the journal entry is never
  changed. **Links are made from the ADR editor only**; the journal view does
  not yet show which decisions mention an entry.
- New Decision with no projects says so and does not open the editor.
- Shared widget helpers from the journal view became `pub(super)`.

## Alternatives considered

- **Project optional, like the journal:** would let reasoning float free of
  any project, contradicting the spec's data model and the per-project number.
- **A global number:** simpler, but "ADR 12" would then say nothing about the
  project; per-project matches how ADRs are used in practice.
- **`MAX(number) + 1` instead of a counter:** reuses the number of the newest
  deleted decision, so an old "see ADR 7" could silently point at a different
  decision.
- **Reserve the number first (`reserve_number`):** a failed insert would burn
  one; a callback-style `insert(make_decision)` avoided that but pushes
  closures across a port. Read-then-verify gets both properties.
- **CASCADE from project to decisions:** would delete reasoning when a project
  is removed; RESTRICT is the safe default for knowledge the user wrote.
- **Tabs for the five texts:** hides content and makes "did I fill them all?"
  hard to see; stacked boxes with one Preview toggle were chosen.
- **Enforcing "accepted needs a decision text":** plausible, but it would block
  saving a half-written record; not enforced.

## Consequences

- No new dependency.
- Schema version is now **6**.
- A decision cannot change project, and a replacement must share the
  project, so there is no way to "move" a decision to another project (write a
  new one instead). Accepted for now.
- Deleting a decision frees nothing: its number stays used, and decisions that
  it replaced keep status *superseded* with no link.
- The list loads every decision and every journal-entry title on each visit,
  like the journal. Fine at personal scale; unified search (next slice) will
  replace the in-list search.