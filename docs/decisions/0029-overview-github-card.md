# 0029 — The Overview's GitHub card: tone, in-card refresh and placement

- Status: accepted
- Date: 2026-12-11

## Context

The GitHub card was nearly always amber and labelled "Cached", because it
called any data older than a day stale and only said "Cached · not a live
reading". It sat at the bottom of the left column, below the recent commits, so
it needed scrolling while the right column had room. It offered no way to
refresh from where the problem was shown.

## Decision

1. **The data stays provider data cached locally.** The chip always starts with
   `Cached`; what changes is whether the data can be relied on, shown as a
   second word and a colour. (Backlog items O1 and O3.)
2. **Tone is a pure function** (`ui/src/overview.rs::github_line`):
   - *Fresh* (green, "Cached · fresh"): the last outcome is not a failure, the
     last **complete** refresh is no older than the limit, no rate-limit wait is
     active, and the person is signed in.
   - *Needs attention* (amber): never refreshed ("Cached · not refreshed"),
     incomplete or truncated ("Cached · incomplete"), or older than the limit
     ("Cached · old").
   - *Problem* (red, "Cached · problem"): the last attempt failed, GitHub asked
     to wait and the wait has not passed, or the person is signed out **after**
     an attempt. A person who has never signed in sees amber, not red, so a
     machine that does not use GitHub does not carry a permanent red card.
3. **The limit** is twice the automatic refresh interval, or 60 minutes when the
   interval is Never (`fresh_limit_ms`). Exactly at the limit still counts as
   fresh. Age is measured from the last complete refresh, not from a partial one,
   because only a complete refresh says the inventory is whole.
4. **Refresh in the card** uses the shared `RemoteRefreshController`, so only
   one refresh runs at a time and Repositories and Settings show the same state.
   The button is disabled while a refresh runs ("Refreshing…") and when signed
   out. When a refresh the person started ends, the card shows its one-line
   result; automatic runs show nothing extra (their failures turn the card red).
   When any refresh ends the Overview re-reads **only** the sync state, the
   sign-in state and the interval (`read_github`): no Git process is restarted.
5. **Placement:** the card is the first card of the right column, so it is
   visible without scrolling. The columns are not otherwise re-balanced.
6. **Styling:** a new class `dl-source-problem` (red edge and tint) joins
   `dl-source-live` (green) and `dl-source-cached` (amber); all three are in
   `STYLED_CLASSES`. The chip uses `chip-live`, `chip-cached` or `sev-problem`.

## Consequences

- `STALE_AFTER_MS` (one day) is gone; the old "more than a day old" sentence is
  replaced by "Older than N: refresh to bring it up to date."
- Times in the card stay absolute (see the module note in `overview.rs`): a
  relative "12 min ago" would go stale on screen.
- "Now" for the age is the time the Overview data was read, so a page left open
  does not turn amber by itself; it is judged again at the next reload or
  refresh. Nothing polls in the background.
- Not done: the single-column layout below ~900 px and re-balancing the columns
  by height (T5), and a GitHub chip in the summary strip.
- No migration, no new dependency.
