# 0026. Drag and drop on the board, and tasks as cards

- Status: accepted
- Date: 2026-12-09

## Context

ADR 0025 shipped the board with menus for every move and left drag and drop
for later. Tasks were also plain rows in a list, hard to tell apart.

## Decision

**Cards.** A task is a raised card (`kanban-card`): the theme's base colour,
a border, rounded corners and a soft shadow, standing on a quieter column
well (`kanban-column`). The app gets its first stylesheet (`ui/src/style.rs`,
installed in the `startup` handler). It uses only the theme's named colours
(`theme_bg_color`, `theme_base_color`, `theme_fg_color`, `borders`,
`theme_selected_bg_color`), so it follows light and dark themes and the theme's
selection colour. A test keeps the class names in the stylesheet and in the
board code in step, and refuses any other colour name.

**What can be dragged.** A card (by any part that is not a button) and a
column (by its title row). Dropping a card on another card puts it before or
after that card, by which half the pointer is on; dropping it on the empty part
of a column puts it last; dropping a column on another column puts it before or
after it. Cross-column moves, same-column moves and column moves all end in the
same `KanbanService` calls the menus use, so every rule (same project, order
by `place`, nothing written when nothing changes) applies unchanged.

**Feedback.** The dragged item dims; a bar shows before or after the card under
the pointer; the target column is outlined (a bar on its left or right edge
when a column is dragged). Near the edge of the board, or of a column, a drag
scrolls it, faster the closer it gets.

**Only the board's own drags are accepted.** The board remembers what it
started dragging; a drop target accepts only while that is set. The drag
carries a fixed word, never a task's text or id, so dropping it into another
program yields nothing useful and text dragged in from elsewhere is ignored.

**The index rule is a pure function.** `drop_index` turns "dropped on this
card, on its near or far half" into the index the move calls take, counting the
list without the dragged card, and returns `None` when the drop would not change
the order (on itself, or exactly where it already is). It is unit- and
mutation-tested; the widgets only report the pointer.

**The menus stay.** They are the keyboard route and the route for anyone who
cannot drag.

## Consequences

- A drag cannot be started from a card's buttons (menu, links); it starts from
  the title, details or padding.
- Autoscroll runs on pointer motion, so a pointer held still at the edge does
  not keep scrolling. A timer would fix that; it was not needed to make long
  boards reachable.
- A reload of the board during a drag (a failed move elsewhere) would rebuild
  the widgets under the drag. Moves are quick and the board only reloads after
  a change, so this was not guarded.
- In the dark theme a card is slightly darker than its column well (the
  theme's own base and background colours), so it reads as inset rather than
  raised; the border and spacing keep it distinct.

## Alternatives considered

- **GTK `ListBox` rows as drop targets**: gives no per-card before/after
  position and mixes poorly with a card layout.
- **Dragging by a grip handle**: safer against accidental drags, but one more
  thing to see on every card; the drag threshold already keeps clicks from
  starting drags.
- **Custom drag content (a boxed type or the task id as text)**: needless; the
  board already knows what it is dragging, and an id in the clipboard of
  another program is a small leak for no gain.
- **Colours of our own for cards**: would break dark and high-contrast themes.
