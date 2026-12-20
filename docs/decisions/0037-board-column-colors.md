# 0037 — Board column colours and where the Board's buttons go

- Status: accepted
- Date: 2026-12-19
- Amends: 0025, 0026, 0036

## Context

Every Board column looked the same, so a board with many columns had no landmarks
(backlog B1). "Add Task…" sat under the cards, and so moved away or off-screen as
a column grew; "New Column…" looked like any other button (B2).

## Decision

1. **A fixed palette, not free colour.** A column has an optional colour out of
   eight (`ColumnColor`: red, orange, yellow, green, teal, blue, purple, pink); no
   colour is the default and what every existing column keeps. The list is short on
   purpose: each hue can be checked against the themes, and nobody has to pick a
   shade. The stored text is the lower-case name; the database has a `CHECK`
   with the same list and reading refuses a value it does not know (it does not guess).
2. **Migration 0012** adds `board_columns.color` (nullable). Rename and recolour
   both go through `update_column`, which now writes the colour; `Column::set_color`
   reports a real change, and `KanbanService::color_column` writes only then.
3. **Look** (`ui/src/board_colors.rs` holds class, name and hue per colour; the
   stylesheet rules are generated from it): a 4 px strip inside the top of the header
   (an inset shadow, so a coloured column does not sit lower than a plain one),
   a 14 % tint of the hue behind the header, and a 55 % tint on the column outline. Text
   stays in the theme's colour. Colour is never the only cue: the name is on
   the column, and every swatch has a tooltip and an accessible name.
4. **Choosing** happens in the column's menu: a *Color* row with "No color" and eight
   round swatches, the current one ringed. It is a real button row, so keyboard
   and screen reader work. Saving reloads the board like any other change.
5. **Contrast is tested** for four themes: the title on every tint (4.5:1), the
   edge against the column background (2.2:1; it is a cue, not the only one), and
   each swatch against the popover (2.2:1; mid-tone hues cannot reach 3:1 on a
   white and a dark surface at once, so swatches also carry an outline ring). A
   guard keeps any two hues from being near-identical.
6. **Buttons (B2).** *Add Task…* moves to the top of its column, under the header, with a
   plus icon. *New Column…* becomes the page's one filled (suggested) button, as *New
   Entry* is in the Journal.

## Not done

- Colour is not shown on cards, in the task reader, the project page or in
  search; the board's Markdown export does not exist (tasks are not exported).
- Colours are per column of one project's board; there is no board-wide theme
  and no "done" styling for the last column.
- A trailing "add column" placeholder at the end of the row was left out; the
  toolbar button is always visible.
- Last write wins if two windows recolour and rename at once (one person, one window).

## Consequences

A seventh preset or a change of hue is one edit in `board_colors.rs` plus the
domain enum and the migration's `CHECK` list; the contrast tests then say whether it fits.
