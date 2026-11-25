# 0012. Remote inventory, refresh policy and fetch

- Status: accepted
- Date: 2026-11-23

## Context

[ADR 0011](0011-github-repository-listing.md) gave us a client that lists the
repositories a GitHub account can see. This decision covers what DevLedger does
with that list (spec §3.1, §3.4, §6, §7) and the one operation that changes a
local repository: fetching. The spec's constraints: remote repositories are
first-class without a local clone; cached provider data says how old it is;
partial results never make the local inventory unavailable; refreshes are
manual or on a configurable schedule; fetching is explicit, updates
remote-tracking references only, and never merges, rewrites or discards; tokens
never reach the command line, disk or logs.

## Decision

### The inventory

- **Remote repositories are `repositories` rows** with a provider and no
  checkout. Provider facts (language, fork/archived, last push, owner kind and
  id, provider description) live in `RemoteDetails`, which is `None` until a
  synchronisation has seen the repository. The person's own `description` is
  never overwritten; the provider's is stored apart and shown when the
  person's is empty.
- **Migration 0004** adds the columns, a per-page listing cache
  (`remote_listing_pages`, slim mapped JSON, replaced wholesale by every
  listing that read a page, ignored when unreadable or read for another
  account) and a one-row-per-provider `remote_sync_state` (last attempt, last
  success, last *complete* read, outcome, failure code, rate-limit wait).
- **Matching** (pure `plan`): a listed repository belongs to the record that
  already has its numeric id, so renames and transfers are followed; otherwise
  it adopts the oldest record known only by `owner/name` (such as one made from
  a checkout's remote URL), so locally registered repositories are not
  duplicated and their checkouts stay linked; otherwise it is new. A record
  with a different id is never adopted (a deleted and recreated name is a
  different repository).
- **Nothing is ever deleted by a refresh.** A repository GitHub stops listing
  keeps an older `last_synced_at`; the UI shows "Not in the last refresh" only
  when that is older than the last *complete* refresh, never concluded from a
  partial one.
- **One transaction** applies inserts, updates, the replaced page cache and the
  state, so cancellation or a crash never leaves a half-applied listing.

### The service and refresh policy

- `RemoteInventoryService::refresh`: one at a time (a second is refused, not
  queued); honours a rate limit GitHub announced earlier without sending
  anything; a listing that stops early is applied and reported as partial; a
  failure on the first page changes no repository and records the attempt;
  dropping the future cancels the request and releases the lock.
- **Policy: manual by default.** A Refresh button, plus an optional interval
  (15 min, 30 min, 1 h, 4 h) in Settings that is **off by default**. The timer
  lives in the UI controller; automatic refreshes never announce failures.
  Every view shows absolute times, never "n minutes ago". Signing out forgets
  the page cache but keeps the inventory.
- The signed-in account's numeric id is remembered at sign-in (and fetched once
  for earlier sign-ins) so "yours", "organisation" and "shared with you" are
  derived from the id rather than the renameable login.

### Fetch

`GitFetch::fetch(root, remote, token)` is the only operation that changes a
repository, and only by adding objects and remote-tracking references. It runs
`git fetch --no-prune --no-recurse-submodules --no-write-fetch-head` for the
primary remote (`origin`, or the only one) with hooks
(`core.hooksPath=/dev/null`), credential helpers, automatic maintenance,
pruning, commit-graph writing and `ext::` transports switched off. It is never
automatic.

- **Repository settings are untrusted.** Before fetching, repository-local
  settings that make Git run a program or load more settings
  (`core.sshCommand`, `core.gitProxy`, `core.askPass`, `credential.*helper`,
  `remote.*.uploadpack`, `remote.*.vcs`, `include.path`, `includeIf.*.path`)
  make the fetch refuse with `UnsafeConfiguration`. The remote's name must be
  one the repository really has.
- **The token goes to GitHub's origin only.** It is offered only when the
  remote's address, *after* `url.*.insteadOf` rewriting (`git remote get-url`),
  has exactly the configured GitHub website origin. Any other remote (another
  host, plain http, ssh, a path) gets no token.
- **Delivery without argv, files or a long-lived environment variable.** Git
  runs under a fixed three-line `sh` wrapper whose stdin is a pipe carrying the
  token: it moves the pipe to descriptor 3, points stdin at `/dev/null`, and
  `exec`s Git (arguments pass through `"$@"`, nothing is interpreted). Git is
  given `GIT_ASKPASS=<DevLedger's own executable>` plus
  `DEVLEDGER_ASKPASS_ORIGIN`. When `main` starts with that variable set it
  answers Git's prompt (user `x-access-token`, password read from
  `/proc/self/fd/3`) and exits before any GTK or logging setup. The helper
  answers only prompts naming the one origin it was started for.
- **Cancellation and timeouts kill the whole process group** (ssh, helpers),
  not just Git; a fetch has a ten-minute limit. Errors are classified
  (unreachable, authentication, unsafe configuration, no remote).

## Alternatives considered

- **Token in an environment variable for `git`:** simpler, but inherited by
  every process Git starts. The pipe is read once by the helper and is empty
  afterwards.
- **`pre_exec` or a crate to pass descriptor 3:** needs `unsafe` (forbidden in
  this workspace) or a new dependency; the `sh` wrapper needs neither.
- **A helper script on disk:** needs a writable, executable temporary
  directory and one more file to keep correct; the program already exists.
- **`http.extraHeader` carrying the token:** puts it in Git's configuration
  environment and in debug traces.
- **Pruning on fetch:** deletes references; never silently.
- **Overriding `core.sshCommand` instead of refusing:** would break a user's
  legitimate global setting; refusing the repository is clearer.

## Consequences

- Requires `sh` and `kill` (the group kill uses the command because `unsafe`
  is forbidden) and `/proc`: Linux only, as the product is.
- The token travels in a kernel pipe buffer until the helper reads it; only
  processes of the same user can observe it, as with the keyring itself.
- A repository with a program-running setting cannot be fetched from
  DevLedger; the message says why.
