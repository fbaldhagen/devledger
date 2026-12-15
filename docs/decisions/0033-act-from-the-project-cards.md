# 0033 — Act from the project page's cards

- Status: accepted
- Date: 2026-12-15
- Amends: 0020

## Context

The project page lists a project's repositories, notes and decisions but could
not create any of them; each needed a trip to another section and choosing the
project again (backlog T4/P2). The project's next actions already had *New Next
Action…* (slice 29) and the Board has its own buttons.

## Decision

1. **Buttons in the card headers** of the project Overview: *Link Repository…*
   on Local repositories, *New Note…* on Recent notes, *New Decision…* on Recent
   decisions. Each starts with the project already chosen. They are drawn only
   when a hook to start them exists (`ProjectOverviewPanel::connect_create`) and
   a project is shown.
2. **One request type.** `Create { LinkRepository, Note, Decision }` and
   `CreateFn = Rc<dyn Fn(ProjectId, Create)>` in `views/project_overview.rs`.
   `ProjectsView::connect_create` handles *LinkRepository* itself (the existing
   dialog, only if that project's page is the one shown) and passes the others to
   the window's `start_from_project`.
3. **Notes** reuse `JournalView::start_note` (the pending-editor pattern, P43),
   with `EntryInput { project, .. }`.
4. **Decisions get the same pattern.** `DecisionsView::start_decision(prefill)`
   keeps the request as `pending_new`, reloads, and opens the editor in
   `apply_loaded`; a failed load drops it. `begin_edit` takes an optional prefill.
   A new decision's starting project is the pure
   `decisions::starting_project(projects, asked_for, filtered_to)`: the project
   asked for, else the list's filter, else the first. (Before, a decision started
   on the filter or the first project only.)
5. **Refusal.** If the Journal or Decisions view is already editing, nothing
   changes and a banner says to finish or cancel first; otherwise the section is
   shown with the editor open. Same behaviour as *New Note about this commit*.

## Not done

- **The global Overview** has no such buttons: its cards span projects, so the
  project would have to be chosen first. Left for a later slice.
- *Journal follow-ups* has no button (a prefilled "follow-up open" note is an easy
  addition).
- The new editors are not recorded in back/forward history, like other editors.
- The page's own *Repositories* card still has its *Link Repository…* button, so
  the same action now appears twice on the page.

## Consequences

- No migration, no new dependency, no change below the UI layer.
- Any further card button needs one `Create` variant and one arm in
  `start_from_project`.
