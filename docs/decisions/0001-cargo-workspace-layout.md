# 0001. Cargo workspace with layered crates

- Status: accepted
- Date: 2026-10-22

## Context

The specification requires strict separation between UI, domain, application
and infrastructure, and expects the product to grow substantially. It permits
a single crate or a workspace.

## Decision

Use a Cargo workspace with one crate per layer (`devledger-domain`,
`-application`, `-infrastructure`, `-ui`) plus a thin `devledger` binary acting
as composition root. Shared versions and lints live in `[workspace.*]`.

## Alternatives considered

- **Single crate with modules:** simplest, but boundaries are convention-only
  and erode over time.
- **Many fine-grained crates (per feature):** premature; adds build and
  maintenance overhead.

## Consequences

- The compiler rejects, for example, GTK imports in the domain.
- Domain and application tests build without GTK installed.
- Slightly more `Cargo.toml` boilerplate. Crates may be split further (for
  example a dedicated `git` crate) when a clear boundary justifies it.
