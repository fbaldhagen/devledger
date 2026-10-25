# 0007. Discovery and live-status UX

- Status: accepted
- Date: 2026-10-26

## Context

Phase 2 exposes discovery and local Git state in the UI. The spec requires that
sync behaviour is understandable and configurable, that live observations are
distinguished from cached data, that stale data is never presented as current,
and that nothing surprising happens in the background.

## Decision

- **Nothing runs unless asked.** Scanning at startup is a preference
  (`discovery.scan_on_launch`), **off by default**, stored in SQLite and shown
  in Settings next to a plain-language note that scans read folder names only.
- **One `ScanController`** is shared by Settings and Repositories. Only one
  scan runs at a time; every view shows the same state (idle, running,
  finished with a report) and any view can start or cancel it. Cancelling is
  cooperative (`CancelToken`); repositories registered before the cancel stay.
- **Git state is observed, never stored.** `StatusService::observe` reads a
  checkout's state on demand (when a repository is opened or "Refresh Status"
  is pressed). Paths are probed first, so a moved folder is reported as such
  without spawning Git. Results are not persisted, so they cannot go stale in
  the database.
- **Honest wording.** Every reading shows an absolute "Checked at HH:MM:SS"
  (a relative "2 minutes ago" would silently become wrong while the window
  stays open). Upstream comparisons say "as of the last fetch", because they
  use the remote-tracking ref and DevLedger has not contacted the remote.
  Staged, unstaged, untracked and conflicted changes are shown separately;
  unfinished merges/rebases and shallow clones are called out.
- **Stale results are discarded.** Status and detail loads carry generation
  counters; a slow response for a previously selected repository is ignored.
- **Errors are specific and recoverable.** Folder-chooser, Git and storage
  failures appear as banners or in-dialog messages in plain language; raw Git
  output is never shown.
- Pure wording logic (`status_text`, scan summaries, issue messages) lives in
  widget-free modules with unit tests.

## Alternatives considered

- **Scan on launch by default:** convenient, but a silent filesystem walk is
  surprising and contradicts the spec's emphasis on understandable behaviour.
- **Persisting status snapshots:** faster first paint, but risks presenting
  stale state as current. Reading is fast (tens of milliseconds) so it is not
  needed.
- **Relative timestamps ("2 minutes ago"):** friendlier but requires a timer
  to stay truthful; deferred.

## Consequences

- Opening a repository costs one inspection per checkout (bounded
  concurrency).
- The unmapped-view check means scan-finished banners only appear where the
  user is looking; Settings always shows the full report.
- Fetching and local/remote comparison with fresh data arrive with the GitHub
  phase and will reuse the same observation model.
