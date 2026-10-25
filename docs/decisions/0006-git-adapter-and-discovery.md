# 0006. Git CLI adapter and repository discovery

- Status: accepted
- Date: 2026-10-25

## Context

Phase 2 needs to find local repositories, read their state, and organise them,
without ever changing them, blocking the UI, or trusting repository content.
The spec requires the Git CLI behind an application-owned interface, bounded
concurrency, timeouts and cancellation, and no execution of repository hooks.

## Decision

**Port.** `GitClient` (application layer) has four read-only operations:
`version`, `locate_work_tree`, `remotes` (cheap), and `inspect` (full
snapshot). Futures are boxed so the port is object-safe. Domain value types
(`RepositorySnapshot`, `HeadState`, `UpstreamState`, `WorkingTreeStatus`,
`InProgressOperation`) describe results; they are observations and are never
persisted as authoritative state.

**Adapter (`GitCli`).** Runs `git` through `tokio::process`:
- at most N processes at once (semaphore); a timeout per process;
- the child is killed when the timeout fires **or the caller drops the
  future**, so cancelling a task cancels the Git process;
- standard output is capped; excess is drained and reported as an error;
- `--no-optional-locks` (inspection never rewrites the index) and
  `-c core.fsmonitor=false` (a repository's config cannot make us run a
  program); `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`; `GIT_DIR`-style variables are
  removed;
- arguments are passed as an argv vector, never through a shell; paths are
  raw bytes, so non-UTF-8 names work;
- failure text is classified into typed errors; raw output is only logged at
  debug level and never shown;
- URLs are stripped of embedded credentials before leaving the adapter.

**Machine-readable output.** `status --porcelain=v2 --branch -z` yields head,
upstream, ahead/behind and change counts in one process. Parsers are pure
functions with unit tests. Staged, unstaged, untracked and conflicted are
separate counters; "upstream gone" is distinct from "no upstream".

**Discovery.** A blocking `FsScanner` (port `RepositoryScanner`) walks the
configured roots using the file types `read_dir` already provides, never
follows symlinks, does not descend into a repository, skips hidden/noise
directories, honours user exclusions, and is bounded by depth and directory
count. Cancellation is cooperative via `CancelToken`.

**Registration policy.** A repository already registered costs no Git call
(it is only marked as seen). New ones get one `remotes` call, bounded to four
at a time. A GitHub remote (`origin`, or the only remote) is matched
case-insensitively to an existing repository record so several checkouts share
one record; otherwise a local-only record is created. Checkout + new
repository are written in one transaction.

**Async in the application layer.** Discovery coordinates processes, so it is
`async` and uses Tokio primitives only (`spawn_blocking`, `Semaphore`,
`JoinSet`); it performs no I/O itself. CRUD services stay synchronous
(ADR 0004).

## Measured (release build, 300 repositories)

| Operation | Time |
|---|---|
| Filesystem scan | 1.8 ms |
| First run: inspect + register all | 433 ms |
| Re-scan, all known (no Git calls) | 2.6 ms |
| Full inspection, 3,000-file repository | 17 ms |

Reproduce with `cargo test --release -p devledger-infrastructure --test
discovery_perf -- --ignored --nocapture`.

## Alternatives considered

- **libgit2 (`git2`):** faster in-process reads, but diverges from the user's
  Git behaviour and config, and adds a native dependency. Revisit only if
  measurements demand it.
- **Reading `.git/config` ourselves:** quicker, but Git must remain the
  authority (includes, conditional config, worktrees).
- **Synchronous `std::process`:** needs polling or helper threads for
  timeouts, and cannot be cancelled by dropping a future.

## Consequences

- Git must be installed (>= 2.35); the app starts without it and logs a
  warning, and Git-dependent features report `GitError::Unavailable`.
- Repositories whose work-tree or git-dir path contains a newline cannot be
  inspected (output would be ambiguous); they are reported, not mis-parsed.
- Non-GitHub remotes are registered as local-only records for now; a provider
  abstraction will extend matching later.
- Killing Git does not kill grandchildren (for example `ssh` during a future
  fetch); process-group handling will be added with fetch support.
