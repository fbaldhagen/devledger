# 0031 — Next actions as first-class items: reader, Markdown details, more room

- Status: accepted
- Date: 2026-12-11
- Amends: 0015

## Context

A next action was a one-line checklist row with a title and plain-text details,
squeezed into a scroller capped at 220 px under projects, repositories, notes and
decisions. It could not be opened, its details could not be formatted, and its
links to a repository, note or decision were invisible. (Backlog T2, P3, R2, J1,
D1.)

## Decision

1. **An action opens inline.** The panel is a two-page stack. The *list* page is
   the old checklist; activating a row (click, or Enter) swaps the same card to the
   *reader*: title, state and times, the links as buttons, the details as safe
   Markdown, and *Mark as Done / Reopen*, *Edit…*, *Delete*, plus *All actions* to
   go back. No new window, no new section.
2. **Showing the same place again keeps the reader open; another place starts at
   the list.** `show` compares the scope. After every reload the reader stays only
   while its action still exists (`actions::reader_survives`), so deleting from the
   reader, or an action vanishing, returns to the list.
3. **Details are Markdown.** The domain type only stores text; the existing safe
   renderer (`markdown.rs`, `markdown_view.rs`) draws it, so every safety rule of
   ADR 0013 applies unchanged. **No migration:** the column was already text, and
   plain sentences read the same as Markdown. The limit stays 16 KiB
   (`MAX_DESCRIPTION_BYTES`). A *single* newline in old plain text now joins into
   one paragraph, like any Markdown; that is the one visible difference for
   existing data. The `0007` SQL comment still says "plain text"; migrations are
   append-only, so this ADR is the correction.
4. **A Markdown field in the shared form dialog** (`FieldKind::Markdown`,
   `FieldSpec::markdown`): monospace editor, *Preview* toggle, a resizable 640 px
   window, `Ctrl+S` saves. Link-open failures show in the dialog's own error line.
   The Board's task form can reuse it (slice 30).
5. **Rows show title, status and links.** A row has the title and a dim detail line
   (first line of the details *without* Markdown markers, then when), and a third
   line naming the repository, note and decision it points to. The project is left
   out of rows (a list is already about one place) and appears in the reader.
   Names are read in the same background call as the list (`read_actions`);
   a name that cannot be read shows a plain word ("Repository"), never an error.
6. **Links are buttons.** They follow the same jump a search result makes, through
   a `navigate` slot on `UiContext` that the window fills in once; before that, and
   in tests, following a link does nothing. A view that is being edited refuses the
   jump with its usual banner.
7. **More room.** The cap on the panel inside a note or decision is 440 px
   (`COMPACT_MAX_HEIGHT`, was 220).

## Not done

- No list of all actions across projects (a natural next step; §10.4).
- The editor is a dialog, not inline, so unsaved text cannot be lost by selecting
  another item.
- Markdown in the first-line preview is stripped only for leading markers
  (`#`, `>`, bullets, numbers); inline markers such as `**` still show.
- Search shows raw Markdown in snippets of next-action details.

## Consequences

- One reader/editor pattern for slice 30 (Board tasks).
- Old descriptions are untouched; nothing is migrated or rewritten.
