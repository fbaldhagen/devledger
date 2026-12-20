# 0035 — The Git Explorer's landing page and switcher

- Status: accepted
- Date: 2026-12-16
- Amends: 0009

## Context

The Explorer opened the first checkout alphabetically, which is rarely the one a
person wants, and switching meant scrolling a plain drop-down (backlog G1). Pins
(ADR 0034) now say which repositories matter.

## Decision

1. **A landing page is what the Explorer shows first.** The Explorer's stack has
   a third page, `landing`: one row per registered checkout, **pinned first**, then
   by name (ignoring case). Nothing is opened just because it comes first
   alphabetically. A row shows the name (★ if pinned), the branch and the projects
   the repository belongs to, and badges for what Git says right now. A click opens
   that checkout's graph.
2. **The rows are the Overview's attention rows.** `landing::landing_rows` builds
   `overview::AttentionRow`s for *all* checkouts (calm ones too) from
   `OverviewService::stored()` and the live `observe` reading, with the same
   wording, severity and colours as the Overview, so a checkout looks the same
   wherever it is listed. No new Git code. The rows appear at once from stored
   data ("Reading…"), then are drawn again with the live readings; a newer request
   discards an older one (generation counter) and aborts its reading.
   A checkout with no reason to look at it says **All clear**; one Git could not
   read shows why.
3. **What is shown when the Explorer is opened** is one pure function,
   `landing::checkout_to_show(asked_for, open, on_landing, registered)`:
   a checkout asked for by another view (a click on an Overview row, a project's
   commit) wins and opens straight to its graph, as before; otherwise the open one
   stays open, unless the person went back to the list; otherwise the landing page.
   A checkout that is no longer registered counts as not there.
4. **Back to the list:** an **All Repositories** button in the toolbar. The
   checkout last opened stays remembered, so choosing it again shows its graph
   without reading it again (the memory lasts for the launch, as before).
5. **The switcher is the toolbar drop-down, made searchable and ordered like the
   landing page** (pinned first, ★ in front): typing narrows it, and **Ctrl+P**
   (inside the Explorer) pops it up. The one order for both is
   `landing::order_key`.
6. **No setting for the start page.** "Landing page / last used / first pinned"
   was offered; the landing page was chosen, so there is no Settings choice.
   Pinning applies to repositories only (no pinned projects).

## Not done

- **No "last commit age" on a row.** It needs a history read per checkout, which
  the Overview's status reading does not do; the row shows branch, projects and
  state.
- The switcher is a searchable drop-down of names, not a popover of cards.
- Rows are not keyboard-navigable beyond what the shared attention-row widget
  already gives (Tab, Enter on a focused row).
- Reading every checkout each time the landing page is shown is bounded by the
  status service but unmeasured with hundreds of checkouts.
- Back/forward does not record the landing page as a place (Explorer places are
  section-only, ADR 0024).

## Consequences

- No migration, no new dependency, nothing below the UI layer changes.
- `overview.rs` exports `project_names`, `projects_of` and `branch_text` to the
  crate; `views/overview.rs` already exported `attention_row_widget`.
- A Settings choice for the start page can be added later by feeding one more
  input to `checkout_to_show`.
