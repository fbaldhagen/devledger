# 0032 — Board task detail, Markdown task descriptions, and the next action ↔ task link

- Status: accepted
- Date: 2026-12-12
- Amends: 0015, 0025, 0031

## Context

A board task was a card with a title, a one-line preview and plain-text details,
and it could not be opened. Slice 29 gave next actions a reader and a Markdown
editor; the backlog (T3, B3) asked for the same on the Board, and for a decision
on how a next action relates to a task (§10.5, item 1). Tasks and next actions
are separate entities (ADR 0025); merging them would have changed both.

## Decision

1. **A task opens inline.** The Board is a two-page stack: the columns (`board`)
   and a task reader (`task`). A click on a card, or Enter/Space on the focused
   card, or *Open* in its menu, opens the reader. The card's own buttons (links,
   menu) take their clicks first and a drag cancels the click, so neither opens a
   task by accident. The reader shows the title, a line with the column and the
   times (*Changed* only when it differs; moving a card does not count, ADR 0026),
   the links as buttons, the details as safe Markdown, **Move to…** (a menu of the
   other columns), **Edit…**, **Delete** and **Board** to go back.
2. **One reader component.** The reader's bar, title, times line, link buttons and
   Markdown body moved out of the next-actions panel into
   `components/detail_reader.rs` (`DetailReader`, `ReaderLabels`). Next actions and
   tasks both use it, as slice 29 promised; the buttons that differ (*Mark as
   Done*, *Move to…*) are added by the owning view.
3. **After every board read the reader is brought in line** by one pure rule,
   `board::reader_after_load(board, pending, open)`: a task a link asked for wins if
   it is on the board; otherwise the open one stays while it exists; otherwise the
   reader closes. So deleting from the reader, a task that vanished, or switching
   project return to the board. Editing, moving or changing an action re-reads the
   board and the reader follows.
4. **Task details are Markdown.** Like slice 29: no migration (the column is text,
   the 16 KiB limit stays), the existing safe renderer draws it (ADR 0013), and the
   task form uses `FieldSpec::markdown` (Preview, `Ctrl+S`, 640 px). The `0009` SQL
   comment still says "plain text"; migrations are append-only, so this ADR is the
   correction. Ordinary sentences read the same; a single newline in old text now
   joins into one paragraph.
5. **The link is on the action, one way.** Migration `0010` adds
   `next_actions.task_id` (`REFERENCES board_tasks ON DELETE SET NULL`, partial
   index). A task does not own its actions: deleting a task keeps them and clears
   the link. An action has at most one task; a task can have many actions. The
   domain gains `NextAction.task` / `NextActionInput.task`; the port gains
   `ActionScope::Task` and `task_project`.
6. **Same-project rule, like decisions.** A task is on one project's board, so an
   action linked to it is in that project: a missing project is filled in, a
   different one is refused (`NextActionError::TaskInOtherProject`). If an action
   names both a decision and a task they must agree. Checked in
   `NextActionService` on create **and** update.
7. **"Shown on both" without a second form.** The task reader embeds a
   `NextActionsPanel` scoped to `ActionScope::Task(id)`; *New Next Action…* there
   starts with the project and the task already set. So the task shows its actions
   (list, reader, edit, done, delete all work), and each action shows
   *Task · title* in its row and reader. That link goes through a new
   `SearchTarget::Task(project, task)`: the window selects the Board, makes that
   project the board's, and opens the task once the board is read
   (`BoardView::open_task`, pending until the load). Back/forward replays it like
   any other jump.
8. **Editing an action keeps its task.** The action editor does not offer the task
   (`apply_edit` keeps every link the editor does not show), so a link cannot be
   changed by accident.

## Not done

- **No way to unlink or move an action to another task** from the UI; the link is
  set only by creating the action from a task's reader. (Deleting the task clears
  it.) A drop-down in the action editor is the natural next step.
- Tasks are still **not in search, the Overview or the Markdown export**, and the
  export does not mention an action's task link (no `format_version` bump).
- Task links from the Overview's action rows still open the host, not the reader.
- No priority, labels or due date on tasks.
- The `Place` recorded for back/forward is the jump target; it does not remember
  that the reader was open when a person leaves the Board by the sidebar.

## Consequences

- Schema version is **10**. A database from slice 29 upgrades by `ALTER TABLE`;
  a test rewinds a database to version 9 and opens it.
- `SearchTarget` has a kind that search itself never produces; every `match` on
  it had to be revisited (the compiler found two).
- The reader is reusable for the next item that needs one (a Journal task link,
  a decision's actions) without copying widget code.