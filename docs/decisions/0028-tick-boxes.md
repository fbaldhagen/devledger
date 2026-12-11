# 0028 — Tick boxes: an outline that shows and a fill that cannot be missed

- Status: accepted
- Date: 2026-12-11

## Context

Every tick box in the application is a plain `gtk::CheckButton` (the done box
of a next action, "Show completed", and "Scan for repositories when DevLedger
starts"). The stylesheet did not touch them, so each showed whatever the theme
draws. On the white, tinted and dark raised surfaces introduced in slice 25 the
empty box blended with the background and a ticked box was easy to miss.

## Decision

1. **One global rule set** in `ui/src/style.rs` on `checkbutton check`, so every
   current and future `CheckButton` is covered without a class to remember.
2. **Empty box:** 2 px outline in the theme's text colour at 70 % opacity
   (`dl_check_edge`, constant `CHECK_EDGE_ALPHA`), filled with the raised
   surface colour, with the theme's gradient switched off.
3. **Ticked (or indeterminate) box:** filled with the theme's text colour, the
   tick drawn in the raised surface colour. Hover darkens the outline;
   disabled boxes are dimmed.
4. **Built only from the theme's text and surface colours, not the accent.**
   Some themes' accents are pale against their own surfaces (a light green on
   white), so an accent fill would not be reliably visible. Text on a surface
   is readable on any theme by definition.
5. **Tests.** The outline must reach 3:1 contrast (WCAG 1.4.11) against the raised
   surface, the canvas and the band and sidebar tints, for Adwaita light and
   dark and for stand-ins for Mint-Y and Mint-Y-Dark; the tick on its fill and the
   ticked fill against the empty box must reach 4.5:1; every state has a rule;
   and the set of views that use a `CheckButton` is pinned, so a new one is added
   on purpose.

## Consequences

- No widget code changed; the three boxes follow the rules automatically.
- The accent colour is not used for tick boxes. That is deliberate (point 4),
  and can be revisited if themes' accents are shown to be reliable.
- `ToggleButton`s (Preview, Archived) are push buttons, not tick boxes, and are
  unchanged.
- Focus rings are the theme's own and were not restyled.
