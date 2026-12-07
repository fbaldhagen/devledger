# 0024. Back and forward through places

- Status: accepted
- Date: 2026-12-07

## Context

The app already had two ways of moving: the sidebar (and `Ctrl+1`..`Ctrl+7`), 
and jumps to a specific item (search results, links from notes, decisions and 
the Git Explorer), which also change section. After a jump there was no way to 
return to where the person had been.

## Decision

- `ui/src/navigator.rs` holds the logic and has no widgets. `History<T>` is a
  bounded list (100 places) with a position: visiting the current place again
  is ignored, visiting a new place forgets everything that was "forward".
  `Navigator` adds a mute flag and a listener on top.
- A `Place` is `Section(Section)` or `Target(SearchTarget)`. A jump to an item
  is **one** place: the section change it causes is muted (`Navigator::quietly`)
  so it is not recorded a second time.
- Stepping moves the position, then replays the place with the same code a
  search result uses. If the target refuses (a journal entry or decision is
  being edited) the position is put back, so a refused step changes nothing and
  the person sees the usual "finish or cancel" banner.
- Entry points: `Alt+Left` / `Alt+Right`, the `XF86Back` / `XF86Forward` keys,
  mouse buttons 8 and 9 (a capture-phase gesture that never claims the click),
  and two flat buttons beside Search. They are the actions `win.back` and
  `win.forward`, disabled while there is nowhere to go.
- Nothing is persisted: the history starts again at each launch.

## Consequences

- Going back to a section does not restore what was selected inside it, except
  for places that were recorded as items. The Git Explorer opened from a
  checkout or commit is recorded as the section only.
- Going back to an item that has since been deleted shows its section with
  nothing selected (the same as following a stale search result).
- Going back to a section that is already showing does nothing visible.
- Mouse buttons 8/9 and the `XF86` keys are untested on real hardware.

## Alternatives considered

- Recording every selection change inside every view: precise, but each view
  would need its own undo logic and the list grows with every click.
- Persisting the history across launches: stale ids, and no user need.
- A header bar with back/forward buttons: the window has none (ADR 0016).
