# 0025. Kanban boards

- Status: accepted
- Date: 2026-12-08

## Context

The specification (§3.9) planned Kanban as an extension once the core
workflows were stable: boards scoped to a project, customizable columns, tasks
that can link to repositories and notes. Phases 1 to 6 and most of Phase 7 are
done, so this is the next slice. The app already has *next actions*, a flat
checklist attached to projects, notes and decisions (ADR 0015).

## Decision

**A task is its own entity.** Next actions stay as they are. A next action
says "what to do next about this note or decision"; a task is a card with a
place on a board. Merging them would have forced one model to serve two
different jobs and a migration of existing data.

**One board per project, with columns the person controls.** A project gets
three columns (To do, In progress, Done) the first time its board is read.
Seeding happens in one transaction, only if the project has no columns. After
that the person can add (up to 12), rename, reorder and delete columns.
Rules, enforced in `KanbanService` and backed by the database:

- A column name is one line of at most 40 characters and is unique within the
  project, ignoring case (the database also enforces the exact-match case).
- A column that holds tasks cannot be deleted, and the last column cannot be
  deleted. Nothing is ever thrown away as a side effect, and a board is never
  silently re-seeded.
- A task can only be moved to a column of its own project.
- A task's decision must belong to the task's project, as for next actions.

**Order is the store's listing order, not a field.** Columns are listed left to
right and tasks top to bottom (`KanbanStore` documents this as its contract).
The domain types have no position. New items go last. Every move goes through
one pure function, `kanban::place`, used by the SQLite adapter and by the test
fake, so the rule exists once. Positions in the tables only need to sort
correctly; gaps are harmless, and a move rewrites the positions of the list it
changes. A task's "changed" time moves only when its *content* changes, never
when it is moved.

**Links.** A task may name a repository, a journal entry and a decision. They
are optional context: deleting any of them clears the link and keeps the task
(`ON DELETE SET NULL`), like notes and next actions. A task form offers only
what belongs to the project: its linked repositories, entries that name the
project or one of its repositories (newest 50), and its decisions. A link the
person already has stays selectable even if it would not be offered.

**Nothing is deleted by deleting something else.** `board_columns.project_id`
and `board_tasks.column_id` are `RESTRICT`. The application only archives
projects, so this matters only to the database as a backstop.

**UI.** A new sidebar section, **Board** (`Ctrl+7`; Settings moves to
`Ctrl+8`), with a project drop-down, one scrolling row of columns, and cards.
The project detail has an **Open Board** button. Every move is available from
a menu on the card (up, down, to any other column), and every column action
from a menu on the column header, so the whole board works from the keyboard.
Descriptions are plain text, never Markdown, so a card cannot carry active
content. A card's links open the repository, note or decision like a search
result does. Only active (not archived) projects are listed.

## Consequences

- Drag and drop was added afterwards ([ADR 0026](0026-board-drag-and-drop-and-cards.md));
  the menus remain the keyboard route.
- Tasks are **not** in the global search, the Overview, or Export/Backup yet.
  The database backup (a copy of the whole file) includes them; the Markdown
  export does not.
- A task has no status beyond its column, no priority, labels or due date.
- A board with 12 columns and long names scrolls sideways. Columns are 290 px.
- Reading a board looks up the names of linked repositories, notes and
  decisions one by one (only for tasks that have links). A note's whole body is
  read to get its title; this was not measured with large notes.
- A task's link to a journal entry is not checked against the project (entries
  can move between projects), same as next actions.
- GitHub issues and pull requests, commits and branches are not linkable yet.

## Alternatives considered

- **Cards backed by next actions**: no new table, but a next action has no
  column or order, and open/done is a single flag. Bending it would have
  complicated an existing, tested feature.
- **Fixed three columns first**: simpler, but the project asked for
  customization, and adding columns later would have changed the schema.
- **An integer position on the domain types**: callers would then have to
  keep positions consistent. Listing order plus one move function is simpler
  to get right (and to test).
- **A board per repository, or several boards per project**: the spec scopes a
  board to a project; several boards can be added later without changing columns.
- **Cascade deletes**: would let deleting a column or project silently remove
  tasks.
