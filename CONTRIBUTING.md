# Contributing

## Commits

We use [Conventional Commits 1.0](https://www.conventionalcommits.org/):

```
<type>(<scope>): <imperative summary, max ~72 chars>

<optional body: what and why, not how>

<optional footer: BREAKING CHANGE: ..., Refs: #123>
```

**Types:** `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`,
`chore`, `style`, `revert`.

**Scopes** (match the crate or area): `domain`, `application`, `infra`, `ui`,
`app`, `db`, `git`, `github`, `search`, `ci`, `deps`, `docs`.

Examples:

```
feat(domain): add validated ProjectName
fix(git): handle detached HEAD in status parsing
build(deps): bump tokio to 1.x
feat(ui)!: replace sidebar with navigation rail
```

Keep each commit small, building and passing tests.

## Quality gate

Before every commit:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Architecture rules

- Dependencies point inward: `ui`/`infrastructure` -> `application` -> `domain`.
- No GTK, SQLite, HTTP or process code in `domain` or `application`.
- Never block the GTK main thread; use `devledger_ui::bridge::BackgroundRunner`.
- Never log tokens, private notes or full diffs.
- Schema changes are new files in
  `crates/devledger-infrastructure/src/persistence/migrations/`; never edit a
  released migration.
- Consequential decisions get an ADR in `docs/decisions/`.
