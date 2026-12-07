# 0023. Theme-aware Markdown colours and small-window behaviour

- Status: accepted
- Date: 2026-12-07

## Context

Phase 7 dark-theme and small-window pass. Findings: Markdown links used a
fixed blue (`#3584e4`) that is below 4.5:1 on dark backgrounds, and quoted text
a fixed mid-grey (about 3.4:1 on dark). At 800x600 the Journal and Decisions
detail panes were cut off on the right with no way to reach the content. In the
Git Explorer a 40-character hash label set the details pane's minimum width, so
at 1024 px the history column was only about 200 px.

## Decision

- `ui/src/theme.rs` (pure): `is_dark` from the text colour, `link_color`
  (`#1a5fb4` on light, `#78aeed` on dark) and `QUOTE_ALPHA` (quotes use the
  normal text colour at 75% opacity). Tests check contrast of at least 4.5:1
  against common light and dark bases.
- `MarkdownView` reads its own text colour when it draws, remembers the source,
  and redraws when mapped or when `gtk-theme-name` /
  `gtk-application-prefer-dark-theme` change.
- `components::fit_width` wraps a detail pane in a sideways-only scroller. Used
  for the Journal and Decisions panes; their page stacks are non-homogeneous in
  width so the window's minimum follows the page shown, not the editor.
- The Explorer's hash label wraps by character.

## Consequences

- Measured minimum window width fell to about 620-680 px (min height 600).
- Below about 1000 px the Journal/Decisions detail pane scrolls sideways;
  usable, not pretty. A real fix would reflow the left list's filter row.

## Alternatives considered

- Looking up the theme's named link colour: deprecated API and not set by every
  theme; the contrast test is easier to keep true.
- Reducing Paned positions only: does not remove the minimum-width problem.
