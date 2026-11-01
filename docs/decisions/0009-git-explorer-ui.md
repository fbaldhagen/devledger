# 0009. Git Explorer UI

- Status: accepted
- Date: 2026-10-28

## Context

The explorer must draw the real commit graph, stay responsive on very large
histories, follow light and dark themes, and keep drawing logic apart from Git
and domain logic (spec section 4.1). GTK's list widgets give each row padding
chosen by the theme, which would break the continuity of graph lines between
rows, and a normal scrolled window would ask Cairo for a surface as tall as
the whole history.

## Decision

- **One virtualised drawing surface** (`CommitList`): a `GtkDrawingArea` that
  draws only the visible rows, with its own `GtkScrollbar` and `GtkAdjustment`.
  Rows have a fixed height, so lines join exactly. Cost is proportional to the
  window, not the history. It handles mouse wheel, click, right-click menu
  (copy hash / subject), and keyboard (arrows, Page Up/Down, Home/End, Ctrl+C).
  Text uses Pango, so fonts, scaling and ellipsising follow the user's theme.
- **Drawing decisions are pure and tested.** `geometry::shapes` turns a layout
  row into lines and a node in lane units and row fractions; `palette` holds
  the 8-colour lane palette; `text` holds wording and diff formatting. Only
  the thin Cairo layer is untested by unit tests (it is exercised visually).
- **Appearance:** conventional dots, S-curve joins, 8 mid-tone colours that
  read on light and dark backgrounds, hollow dots for merges, a ring on the
  HEAD commit, and coloured labels for branches, remote branches and tags.
  Background, selection and text colours are read from the active theme.
- **Lane cap:** ten lanes are drawn; wider rows fold extra lanes into the last
  one and show "+N". The layout algorithm itself is uncapped (ADR 0008).
- **Adaptive columns:** the author column, then the date column, are dropped
  before the subject gets cramped; labels may take up to half the text area.
- **Details pane:** commit metadata, clickable parents, a "changes relative
  to" chooser for merges, a file list with line counts, and a diff view whose
  lines are tinted with translucent colours (readable in both themes).
  Diffs load per file, on demand.
- **Local changes** is a sidebar entry showing staged, unstaged, untracked and
  conflicted files; staged and unstaged files have diffs, others explain why not.
- **Paging** uses the adaptive `PageSizer` (ADR 0008) and loads more history
  when the viewport nears the end. Generation counters discard stale results.
- **Navigation:** *Open in Explorer* on a checkout in Repositories jumps here.

## Alternatives considered

- **`GtkListView` with a per-row `DrawingArea`:** theme row padding breaks line
  continuity, and per-row widgets are costly at scale.
- **`GtkDrawingArea` inside a `GtkScrolledWindow`:** requires a surface as tall
  as the whole history.
- **A `GtkWidget` subclass using the snapshot API:** better integration, but
  considerably more boilerplate; the drawing-area approach is sufficient and
  isolated behind `CommitList`.

## Consequences

- The graph is not exposed to assistive technology as individual rows; the
  surface is labelled and fully keyboard operable. Row-level accessibility is
  a known follow-up.
- Rows are held for all loaded history (about 65 bytes per commit plus the
  commit summaries). On a 120,000-commit repository the process stayed under
  145 MiB after scrolling to commit 87,500.

## Defect found by the stress test

A full page plus the "is there more?" probe commit exceeded the adapter's own
limit, so the last full page looked like the end of history (loading stopped
at 7,500 commits). Fixed by a shared `MAX_LOG_REQUEST` constant with a
compile-time check, and an end-to-end regression test with more than one
maximum page of commits.
