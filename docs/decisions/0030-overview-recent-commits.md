# 0030 — The Overview's recent commits: repository chip, counts and which repositories

- Status: accepted
- Date: 2026-12-11

## Context

The Recent commits card read three commits from each checkout, listed twelve,
and asked at most forty checkouts. None of this could be changed. A row said
where a commit was found only inside a grey line of small type, and a person who
follows a few repositories closely could not leave the rest out. (Backlog O2.)

## Decision

1. **Three settings**, stored in `app_settings` as three independent keys:
   `overview.commits_per_repo`, `overview.commits_total`,
   `overview.commit_sources`. Counts come from short menus
   (`COMMITS_PER_CHECKOUT_CHOICES` = 1, 2, 3, 5, 10; `RECENT_COMMITS_CHOICES` =
   5, 8, 12, 20, 30). A stored number nobody offers falls back to its default
   (3 and 12, the old fixed numbers), **key by key**. `RecentCommitSettings` can
   only be built from offered counts, so a bad value never reaches a Git
   process. Each key is valid alone, so a write that stops half way still leaves
   usable settings (the port has no transaction across keys, and none is needed).
2. **Which repositories** is `CommitSources::All` or `Chosen(set of checkout
   ids)`. The stored form is `all` or `chosen:` + sorted ids. Anything that is not
   exactly that (garbled, a bad id) means **All**: damaged settings must show
   more, never hide commits. An empty choice is allowed and shows nothing, with a
   card that says why. A repository registered *later* is **not** added to a
   choice by itself (the menu says so); a choice naming a checkout that is gone
   is harmless and is pruned the next time the menu saves.
3. **The choice is applied before the cap.** `choose_sources` filters the
   readable, project-first list; `MAX_COMMIT_SOURCES` (40) then still bounds the
   Git processes. `RecentCommits.excluded` counts the readable checkouts the
   choice left out (never unreadable ones), and the card says so: "N checkouts
   not shown by your choice". `skipped` keeps meaning "left out to keep the page
   quick".
4. **A repository chip on every row.** `CommitRow` now carries `place` (shown as
   a chip, middle-ellipsised, full name in a tooltip) and a detail line of
   *projects · author · hash · time*. Project names (active projects of the
   commit's repository, sorted) appear on the global Overview only
   (`with_projects`); a project's own page omits them.
5. **"Show…" menu in the card header** (`views/commit_menu.rs`, rules in
   `commit_menu.rs`). It rebuilds from the current settings every time it opens.
   **Nothing happens while it is open**: the choice is applied once, when it
   closes, and only if it differs from how it opened (compared after pruning
   unknown ids, so a stale id is not a change). Applying updates the page at
   once, saves in the background (a failure shows "could not be remembered" in
   the card; the choice still holds for this session) and re-reads **only the
   commits**, from the statuses already read: no checkout is observed again. If
   the checkouts are still being read, that read notices the new choice when it
   ends. Ticks are kept while "All repositories" is selected, so switching back
   and forth loses nothing, and opening on "All" starts with every box ticked so
   a switch to "Only those I tick" changes nothing until a box is cleared. One
   `MenuButton` lives as long as the view, so redrawing the page does not
   destroy an open menu.
6. **The project page follows the counts, not the choice.** It reads every
   checkout of the project (the choice is a global one about which repositories
   to follow, and a project is already a narrower list) with the same per-
   checkout and total numbers; its caption says the numbers.
7. **Tick boxes** in the menu are plain `CheckButton`s, so the ADR 0028 styling
   applies; the test that pins the views using one lists the new view.

## Consequences

- No migration and no new dependency; schema stays 9.
- Choosing pinned repositories is not offered yet: pins arrive in slice 32 and
  can become a third `CommitSources` variant without changing the stored keys
  of today (an unknown value already reads as All).
- The page still reads every checkout's status on launch; the choice limits only
  the Git history reads. The "Local repositories" card is unchanged.
- The card has no keyboard shortcut of its own; the button is reachable by
  `Tab` and operable from the keyboard like any button.
- Mutation-tested: the per-checkout count, the total, the source filter, the
  excluded count, the damaged-value fallback, the stored order, the offered-
  value filter, the preference keys, the project names, the note, the menu's
  starting ticks, its offered-count guard and its all/chosen switch.
