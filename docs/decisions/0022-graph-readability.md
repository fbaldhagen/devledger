# 0022. Graph readability: adaptive lanes, font-aware rows, hover tips

- Status: accepted
- Date: 2026-12-07

## Context

Phase 7 starts with the Git Explorer's graph. Looking at synthetic histories
(3,000 commits, 14 and 30 concurrent branches) showed:
branch names sharing a long prefix were indistinguishable after truncation;
truncated subjects and labels could not be read in full; rows had a fixed
26 px height that clips with a larger system font; and with more than 10 lanes
the extra lanes were folded into the tenth, so a commit on lane 14 was drawn
on top of lane 9 under a terse "+5". Drawing itself was already virtualised
(ADR 0008), so speed was not the problem.

## Decision

- **Middle ellipsis** for branch and tag names in the sidebar
  (`MasterList::with_title_ellipsis`) and in the ref labels, so both ends stay
  readable. Subjects keep end ellipsis.
- **Hover tip** per commit row: whole subject (capped at 300 characters), short
  hash, author, date, every reference at the commit (up to 12, then a count)
  and, when lanes are folded in that row, a sentence saying so. Plain text,
  never markup (repository data is untrusted). Wording is the pure
  `explorer::text::commit_tooltip`.
- **Row height follows the font** (`geometry::row_height`: text height plus
  12 px, at least 26 px). It is re-measured when `gtk-font-name` or
  `gtk-xft-dpi` change and on resize, keeping the same commit at the top. All
  rows share one height so lines still meet at row borders.
- **Adaptive lanes** (`geometry::graph_metrics`): the graph column may use at
  most 30% of the history column (never less than 120 px). Lanes keep 14 px
  spacing when they fit, are squeezed down to 7 px before any lane is hidden,
  and only then are the outermost lanes folded behind a "+N" mark. Dots shrink
  with the spacing (`node_radius`). 30% rather than 40% because 40% pushed the
  date column out at a typical 540 px history width.

## Alternatives considered

- Keeping a fixed cap of 10 lanes: simple, but hides structure that fits.
- Scaling lane width with the font: not done; lines stay legible at 2 px.
- Horizontal scrolling of the graph: more code and a second scroll axis.

## Consequences

- The graph column width still depends on the widest loaded part of history, so
  it can change as older pages load (as before).
- A history wider than about 16 lanes at 540 px still folds; the hover tip says
  so.
