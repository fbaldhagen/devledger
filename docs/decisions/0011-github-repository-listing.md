# 0011. Listing GitHub repositories

- Status: accepted
- Date: 2026-11-20

## Context

The remote inventory (spec §3.1, §3.4, §6) starts with listing every repository
the signed-in account can access. The spec requires pagination, conditional
requests and caching, rate-limit handling, partial results that never make the
local inventory unavailable, typed provider models that do not leak into the
domain, cancellation, and tests that never touch live GitHub.

## Decision

**A narrow port.** `GitHubApi::list_repositories(token, previous_pages)` in
`devledger-application` returns a `RepositoryListing`: the pages that were read,
a status, and GitHub's reported rate-limit position. The items are
`RemoteRepositoryInfo` values in DevLedger's own terms (owner kind, visibility,
language, fork/archived flags, last push). Wire types live in
`infrastructure/github/wire.rs` and are mapped at the boundary.

**Honest outcomes.** The call fails only when not even the first page could be
read. Anything later yields a listing with `Partial { error }` (unauthorised,
rate-limited, network, malformed), or `Truncated` when the page limit (50
pages = 5,000 repositories) is reached. Pages already read are kept. Only a
`Complete` listing says which repositories are *no longer* accessible, so a
consumer must never delete or hide repositories on the strength of a partial
one. Entries GitHub sends that cannot be understood are left out and counted
(`skipped`) rather than failing the page or being guessed at; a visibility that
is neither stated nor derivable is never assumed.

**Conditional requests are per page, and the caller owns the cache.** The list
as a whole has no ETag, so each page is a cache entry keyed by its exact
address, carrying its ETag, its `next` address and its mapped repositories.
The adapter is handed the previous pages and returns the new ones; it holds no
state and does no I/O besides HTTP. A `304` reuses the cached page without
costing rate limit (and continues from the cached `next` if the 304 omits
`Link`). A `304` is believed only if a validator was actually sent. A validator
that cannot be sent (it may have come from disk) means "download again".
Persisting pages is the sync service's job (next slice), where it can share a
transaction with the repository upsert.

**Stable order.** Listing uses `sort=full_name&direction=asc`. Sorting by
activity would reshuffle pages as repositories receive pushes, invalidating
validators and causing repositories to appear twice or be missed mid-listing.
Overlap is still tolerated: a repository is listed once, first occurrence wins.

**Rate limits: stop, do not retry.** A 403/429 is a rate limit when headers say
so (`retry-after`, or `x-ratelimit-remaining: 0` with a reset time) or when a
403 body mentions a rate limit (GitHub's header-less secondary limits). The
reported wait is `Retry-After` if present, else the reset time only when the
primary allowance is spent, else GitHub's "about a minute". The adapter also
stops *before* a further request when the last response says the allowance is
spent. It never sleeps through a limit; surfacing the wait is the caller's call.

**Bounded transient retries.** Network errors and 502/503/504 are retried
twice with short backoff (configurable; empty disables). Nothing else is
retried.

**The token goes only where it should.** HTTPS only (loopback http for tests);
redirects are never followed; every next-page address must begin with exactly
`<api address>/user/repos?` (so another host, a user-info trick, a different
endpoint or a path that merely starts the same way is refused); a next address
already visited ends the listing; the `Authorization` header is marked
sensitive; pages are size-capped (8 MiB; the error bodies read to recognise a
rate limit, 16 KiB); tokens are never logged.

**Relationship is derived, not stored.** `RemoteRelationship` (owned /
organisation / other) is computed from the owner's kind and numeric id against
the account id, so it follows the account rather than an opinion saved earlier.

## Alternatives considered

- **Adapter-owned cache table:** couples the HTTP adapter to SQLite and splits
  one logical sync across two transactions.
- **Caching raw JSON bodies:** large (hundreds of KiB per page) and ties stored
  data to GitHub's wire format. Mapped, slim records are smaller and ours.
- **Sorting by `pushed`/`updated`:** useful ordering, but unstable pages (above).
  The UI can sort locally.
- **Sleeping and retrying through rate limits:** hides a long wait from the
  person and risks hammering a limited API.
- **A `url` crate parse for link validation:** a plain prefix comparison against
  a validated base fails closed and has no parsing edge cases.

## Consequences

- Nothing consumes the port yet; slice C adds the sync service, the page cache
  table, new `repositories` columns and the UI. Until then this is tested only
  against the local mock server.
- A listing is up to 50 sequential requests; that cap is a constant in
  `ListingConfig` and reported as `Truncated`, not silent.
- GitHub Enterprise Server is reachable through `GitHubEndpoints::custom` but
  untested against a real instance.
- Live GitHub has never been contacted by any DevLedger code. Real-world
  behaviour (header spelling, secondary-limit wording, ETag support on this
  endpoint) is as documented by GitHub, not observed.
