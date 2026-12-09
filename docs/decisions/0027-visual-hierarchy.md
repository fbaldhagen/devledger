# 0027 — Visual hierarchy: surfaces, cards, chips and a generated stylesheet

- Status: accepted
- Date: 2026-12-09

## Context

The application was one flat grey page. Sections were separated only by
whitespace, the sidebar and content looked alike, severity classes (`warning`,
`error`) did not colour labels under the plain GTK Adwaita theme, and the three
kinds of information the spec asks us to keep apart (live, stored, cached) had
no visual difference.

## Decision

1. **Surfaces.** Four levels, all taken from the theme so light, dark and other
   accents carry through: the canvas (`theme_bg_color`), the sidebar (canvas
   shaded darker), raised surfaces (`theme_base_color`: cards, list panes,
   readers) and tinted bands (toolbars, list headers, card headers).
2. **One accent, three meanings.** The accent is the theme's own selected
   colour (selection, source "Stored"). Three fixed hues carry meaning only:
   green = live, amber = needs attention / cached, red = problem.
3. **Cards and chips** (`components/card.rs`). A card has a header (title and a
   chip) and a body. The chip names the kind of information (`Live`, `Stored
   here`, `Cached`) and colours the header edge. Attention rows carry a left
   edge and chips coloured by severity.
4. **Our own type scale** (`dl-page-title`, `dl-detail-title`, `dl-card-title`,
   `dl-section-title`, `dl-meta`) instead of the theme's `title-N`/`heading`
   classes, which not every theme ships.
5. **The stylesheet is generated** (`style::css()`): the palette is computed from
   constants so tests can check contrast. Text on a tinted chip is mixed from
   the hue towards the theme's text colour, so one hue reads on light and dark.
6. **Overview**: a summary strip (needs attention / open actions / follow-ups,
   pure logic in `overview::summary_tiles`) above two columns: this machine on
   the left, remembered notes and actions on the right.
7. **Sidebar** grouped (Workspace / Engineering memory) with a rule above
   Settings, drawn by the list's header function so row indices are unchanged.
8. List panes put the search box and filters in one tinted band; detail panes
   have a header band and cards.

## Consequences

- Only `@theme_bg_color`, `@theme_base_color`, `@theme_fg_color` and
  `@theme_selected_bg_color` are read from the theme; a test refuses any other
  colour name that is not defined by the stylesheet itself.
- `@define-color`, `alpha()`, `mix()` and `shade()` are used because GTK 4.14
  has no `color-mix()`. Newer GTK versions still accept them.
- A chip's contrast against its own tint is tested for Adwaita's light and dark
  colours (>= 4.5:1). Other themes are not tested.
- Class names used by shared widgets are listed in `card::STYLED_CLASSES` and a
  test fails if one is not styled.
- Not done: iconography, a per-view empty-state redesign, a reduced-motion or
  high-contrast pass.
