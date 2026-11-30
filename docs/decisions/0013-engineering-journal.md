# 0013. The engineering journal and safe Markdown

- Status: accepted
- Date: 2026-11-28

## Context

Phase 5 begins with the journal (spec §3.5, §7.1): notes that preserve why work
was done. Entries are Markdown written by the person, but they routinely hold
text pasted from elsewhere (issues, web pages, stack traces), and the spec
requires Markdown to be rendered safely, "without executing arbitrary embedded
content". Entries must stay useful on their own, survive the deletion of the
things they mention, and be searchable.

## Decision

### Data

- **`JournalEntry`** (domain): title, Markdown body, optional project,
  repository, commit and branch, tags, follow-up status (none / open / done),
  created and changed times. Only the title is required.
- **Validated fields.** `EntryTitle` (one non-empty line, at most 200
  characters), `Tag`, `CommitRef` (7 to 64 hex characters, stored lower-case),
  `BranchRef` (shaped like a name Git would accept; a leading `-`, spaces,
  `..` and similar are refused so a stored name can never pass for an option).
  The body is at most 1 MiB, contains no NUL, and is stored with `\n` line
  endings. Raw input is turned into an entry by `JournalEntry::create`, or
  applied by `revise`, which **leaves the entry untouched on error** and moves
  `updated_at` **only when something really differs**.
- **Tags** are canonicalised: `#Bug Fix` and `bug-fix` are one tag (leading `#`
  dropped, case folded, whitespace runs become `-`). At most 20 per entry, 40
  characters each, no commas or control characters. They are stored in the
  order written.
- **Migration 0005**: `journal_entries` and `journal_tags` (cascade on entry
  delete), with `CHECK`s that repeat the domain's limits as a second line of
  defence. The project and repository links are `ON DELETE SET NULL`:
  **deleting a project or repository never deletes the notes about it**; the
  link just goes away. An entry and its tags are always written in one
  transaction.
- **Search** for this slice filters the loaded entries by title, body and tags
  in the list. It is deliberately simple; unified search (FTS5 across projects,
  repositories, notes and decisions) is a later slice and will replace it.

### Rendering Markdown safely

Markdown is parsed with `pulldown-cmark` (default features off) in
`ui/src/markdown.rs` into a flat, GTK-free `Document`; a thin renderer draws it
in a read-only `TextView`. The rules live in the parser module and are tested
there:

- **Raw HTML is never interpreted**; it is shown as the literal text it is.
- **Images are never loaded**; they appear as `[image: alt text]` and their
  address is neither shown nor used.
- **Only `http`, `https` and `mailto` links are clickable**, and only by an
  explicit click that is not part of a text selection. The destination is
  shown in a tooltip first. Every other destination (`javascript:`, `file:`,
  `data:`, `ftp:`, relative paths, anything with whitespace or control
  characters, over 2,048 bytes) renders as plain, inert text. The scheme
  allowlist is tested separately from the "looks like a host" check, because
  `javascript://example.com/%0Aalert(1)` passes the second.
- **Bidirectional overrides and control characters are removed** from the
  text (so a note cannot show one thing and mean another).
- **Size is bounded**: the first 1 MiB is read, at most 10,000 blocks are
  produced, indentation is capped, and the result says when it cut; an
  adversarial document (50,000 `>`, thousands of nested items, unmatched
  brackets) neither panics nor runs away.
- Soft line breaks are spaces, as in CommonMark. Bare URLs are not turned into
  links (`<https://…>` is).

### The view

A list with search and filters (tag, follow-up), a reading pane, and an editor
with a Preview toggle and tag suggestions drawn from existing tags. While an
entry is open for editing, the list and filters are disabled, so typed text
cannot be lost by a stray click; leaving the section keeps the editor as it is
and re-entering it does not reload over it. Cancelling a changed entry asks
first; a rule-breaking save stays in the editor with a plain-language message
that clears as soon as anything is edited. Deleting asks first.

## Alternatives considered

- **Rendering HTML in a web view:** a large dependency and exactly the attack
  surface the spec says to avoid.
- **Sanitising HTML instead of refusing it:** sanitisers are a moving target;
  showing it as text is both safe and honest about what the author wrote.
- **GTK `EntryCompletion` for tag suggestions:** deprecated since GTK 4.10;
  suggestion buttons are accessible and need no deprecated API.
- **A fixed set of tag categories:** too rigid for notes; free tags with
  suggestions give consistency without friction.
- **Storing a plain-text copy for search now:** premature before the unified
  search design.

## Consequences

- One new dependency, `pulldown-cmark`, and its helper `unicase`.
- A large entry is parsed and drawn on the GTK main thread. A 4,000-item
  entry (~300 KB) drew without noticeable delay in testing; the limits above
  bound the worst case, but a much slower machine may show a pause.
- Link buttons are reachable by mouse only; there is no keyboard way to open a
  link yet.
