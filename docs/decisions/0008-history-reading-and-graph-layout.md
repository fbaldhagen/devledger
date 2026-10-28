# 0008. History reading and graph layout

- Status: accepted
- Date: 2026-10-27

## Context

The Git Explorer is DevLedger's defining feature. It must show real history
as a graph, stay usable on large repositories, never modify or trust a
repository, and keep layout logic independent of any widget. Phase 3 is built
in two slices; this ADR covers the first: the history reader and the layout
algorithm. The widget and views follow.

## Decision

**A separate `GitHistory` port.** Repository state (`GitClient`) and history
reading (`GitHistory`) are different concerns with different callers, so they
are separate traits. Both are implemented by `GitCli`. Operations: `refs`,
paged `log`, `commit_details` (against a chosen parent), `file_diff`,
`working_tree`, `compare`.

**Safe reading.** In addition to the rules in ADR 0006:
- `log.showSignature=false`: history is readable without ever invoking `gpg`;
- diffs run with `--no-ext-diff --no-textconv`, so repository-configured diff
  drivers never execute;
- `GIT_LITERAL_PATHSPECS=1` and `--`: file names are literal (a file called
  `*.txt` or `-n` is just a file);
- `GIT_NO_LAZY_FETCH=1`: partial clones never fetch objects over the network;
- ref names must be fully qualified (`refs/...`), are validated twice
  (application and adapter), and follow `--end-of-options`;
- `-z` and fixed separators for every parsed format; paths stay raw bytes;
- the runner stops reading and kills Git once an output cap is reached; large
  diffs return a useful prefix flagged as truncated.

Each security property has a test that includes a *control*: ordinary Git is
shown to run the hook/driver/gpg, proving the test setup is meaningful.

**Topological order.** History is read with `--topo-order` (children before
parents), which the layout requires. Paging uses `--skip/--max-count` and asks
for one extra commit to learn whether more exist, avoiding a full count.

**Layout (`devledger_domain::git::graph`).** A pure, incremental lane
assignment. Open lanes (each waiting for a specific parent) persist between
pages, so paging gives the same rows as a single pass (tested). Lanes are
reused when a branch ends, keeping graphs narrow. A side branch joins an
existing lane from its own row, freeing its column early. Each row carries
exactly what a renderer needs: node lane, joining lanes, pass-through lanes,
and one edge per parent. Lane colours are stable per branch.
A randomised property test over generated DAGs checks that every parent edge
stays open down to its parent's row and that lane occupancy is continuous from
row to row. The layout never caps width; renderers clip at a lane limit and
show "+N more".

**Adaptive paging.** Measured on a 120,000-commit repository (release build):

| | no commit-graph file | with commit-graph file |
|---|---|---|
| page of 500, skip 0 | 772 ms | 12 ms |
| page of 500, skip 100,000 | 744 ms | 180 ms |

Layout of all 120,000 commits takes 82 ms (0.69 µs/commit); the rows occupy
about 7.8 MiB. Without a commit-graph file Git re-walks history on every page,
so cost is per *page*, not per commit. `PageSizer` therefore grows the page
size (500 up to 5,000) when a page is slow and shrinks it when Git is fast.
DevLedger never writes to a repository, so it does not create the file; the
documentation recommends `git maintenance start`.

## Alternatives considered

- **One long-lived `git log` process streaming commits:** avoids re-walking
  but needs stateful process management and cancellation; the adaptive pager
  achieves most of the benefit statelessly.
- **libgit2 revwalk:** faster in-process, but a second source of truth for
  repository behaviour and a native dependency.
- **A fixed lane cap in the layout:** hides information in the data layer;
  clipping belongs to the renderer.

## Consequences

- First paint of a huge repository without a commit-graph file takes about
  0.8 s; later pages arrive in larger batches.
- Graph rows are retained for loaded history (about 65 bytes per commit);
  the widget may drop far-away rows later if needed.
- Untracked files are listed but have no diff in this slice.
