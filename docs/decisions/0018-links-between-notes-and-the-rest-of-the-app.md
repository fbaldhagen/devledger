# 0018. Links between notes and the rest of the app

- Status: accepted
- Date: 2026-12-04

## Context

Notes, decisions and next actions could each point at other things (a journal
entry stores a commit and a branch; a decision lists related entries; an action
may name a repository), but nothing showed those links from the other end. The
spec (§3.5–§3.7) wants engineering context reachable from where the work is.
Choices: a button in the explorer's commit pane that opens the journal editor prefilled; 
the repository picker as a drop-down of the project's repositories, shown only when
a project is known. No migration was needed: every link already had its column
or table.

## Decision

### Decisions that mention an entry

`DecisionStore::list_decisions_linking(entry)` returns `DecisionSummary` values
(id, project, number, title, status), newest change first, with one join over
`decision_journal_links`. The Journal reader asks for them each time an entry is
shown and lists them as links under the entry ("Mentioned in 2 decisions"); the
list stays hidden when there are none. A link is followed through the window's
existing search navigation, so it behaves exactly like a search result,
including the refusal while a decision is being edited.

### Notes about a commit

`JournalStore::list_entries_for_commit(commit, repository)` returns
`EntrySummary` values (no body), newest first, at most 50.

- **Matching.** An entry stores an abbreviated or full hash (7–64 hex
  characters). It is about a commit when what it stored is the *start of the
  commit's full hash*. The comparison is `substr(?1, 1, length(commit_id)) =
  commit_id`: no user text is ever a `LIKE` pattern, and a stored text longer
  than the hash cannot match. (The hand-off described this as "a commit that
  starts with this commit's hash"; that is the wrong way round, because a short
  stored hash is the common case.)
- **Repository.** Hashes are not unique across repositories, so an entry that
  names a repository is only about the commit *in that repository*. With the
  checkout's repository known, entries naming another repository are left out;
  entries naming none always match. With a checkout that belongs to no known
  repository, only entries naming none are shown.
- `JournalService::notes_for_commit` validates the text as a `CommitRef` first;
  text that is not a hash finds nothing instead of failing.

The explorer's commit pane shows the notes as links to the Journal and a **Link
a Note to This Commit…** button. The button starts a new entry whose editor
holds the checkout's repository, the full commit hash and, when a local or
remote-tracking branch is selected in the sidebar, that branch. Tags, other refs
and "All branches" fill in no branch, because the commit may belong to several.
The note is not saved until the person saves it; an untouched, prefilled editor
cancels without asking (the prefilled values are the editor's baseline).
Working-tree changes have no commit, so that pane shows none of this.

The editor needs the project and repository lists, which a load provides. The
journal view therefore keeps the requested note as *pending* and opens the
editor when the load arrives; a failed load drops it, so an editor never opens
later unannounced. The request is refused with a banner while another entry is
being edited.

### Repository-scoped next actions

- A **repository's detail page** now shows a Next actions panel
  (`ActionScope::Repository`). A new action there names the repository and no
  project, because a repository can belong to several projects.
- The **New** and **Edit** forms offer a *Repository (optional)* drop-down
  whenever the action has a project: "No repository", then the project's
  repositories in their order. The repository the action already names starts
  selected; if the project does not list it, it stays in the list marked "(not
  in this project)" so saving never silently drops it. The choices are read when
  the form opens; if that lookup fails the form opens without the drop-down.
  The form dialog's `Choice` field now honours an initial selection.
- Search: an action that names only a repository now opens that repository.
  Order of preference is unchanged: decision, journal entry, project,
  repository.

## Consequences

- No schema change (version stays 8). Two small read-only queries were added to
  ports that already existed.
- Looking up notes costs one scan of `journal_entries` restricted to rows with
  a `commit_id`; with thousands of entries this was not measured.
  An index on `commit_id` is the obvious next step if it ever shows.
- The Journal and Git Explorer views now know about each other only through
  two callbacks the window supplies (`connect_navigate`, `connect_notes`).
- Notes whose stored hash is *longer* than a SHA-1 commit's are never found for
  it; that case does not arise with SHA-1 repositories.
- Not done: moving an entry's commit link from the explorer, listing notes for a
  whole branch, and prefilling the project of a note from the repository.
