# 0005. UI structure and patterns

- Status: accepted
- Date: 2026-10-24

## Context

The spec asks for a GTK-native, keyboard-friendly desktop UI with resizable
panes, loading/empty/error states, no business logic in widget callbacks, and
no blocked main thread. GTK-rs offers two styles: GObject subclassing per
widget (heavy boilerplate) and plain Rust structs that compose stock widgets.

## Decision

- **Navigation:** a `GtkListBox` sidebar (`navigation-sidebar`) next to a
  `GtkStack`, inside a `GtkPaned` so the sidebar is resizable. The `Section`
  enum is pure data (ids, titles, icons, accelerators) and is unit-tested.
  Shortcuts: `Ctrl+1..7` jump to sections, `F5`/`Ctrl+R` refresh, `Ctrl+Q`
  quits. Data is reloaded each time a section is entered.
- **Views are plain structs** holding widgets, wired in a constructor, and
  shared with signal closures through `Rc`. They live as long as the window,
  so the resulting reference cycles are intentional.
- **Master/detail lists** share one generic `MasterList<T>`: a
  `gio::ListStore` of `BoxedAnyObject` -> `FilterListModel` (search) ->
  `SingleSelection` -> recycling `ListView`. Items are typed domain values;
  rows are rendered from a small `RowContent` value.
- **Every data region uses `StateStack`** (loading / empty / error / content),
  so states cannot be forgotten. Refreshing never blanks an already-loaded list.
- **All use-case calls go through `UiContext::call`**, which runs the blocking
  service on Tokio's blocking pool and returns the result on the GTK main
  thread (ADR 0002, ADR 0004). Each load increments a generation counter so a
  slow, superseded response is discarded instead of overwriting newer data.
- **Forms** use one modal `present_form` dialog. Submission is asynchronous;
  the dialog stays open and shows the error in context until the work
  succeeds.
- **Errors for people** are produced by one function (`errors::user_message`);
  technical details go to the log, not the screen.
- **Icons** are requested as ordered candidate lists and resolved against the
  active theme, because icon themes differ in the names they ship.
- No custom CSS yet; only stock GTK style classes, to keep the look aligned
  with the user's theme.

## Alternatives considered

- **Subclassed GObject widgets:** idiomatic but verbose; not justified yet.
- **`GtkStackSidebar`:** less control over rows and shortcuts.
- **`GtkInfoBar` / `AdwToast`:** deprecated / libadwaita-only; a small custom
  banner is enough.

## Consequences

- Little widget-level logic is unit-testable; behaviour is verified by pure
  tests (navigation, errors, bridge) plus a manual/headless smoke test.
- `MasterList` keeps list views consistent and small.
- Dialog and row code must keep passing data through services, never straight
  to the database.
