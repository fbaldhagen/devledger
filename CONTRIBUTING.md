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
cargo build --workspace      # without tests: catches features enabled only by dev-dependencies
cargo test --workspace
```

## Tests that need Git

Integration tests create real repositories in temporary directories and run
the system `git` with an isolated environment (no global/system config). They
never touch your own repositories. Optional timing run:

```sh
cargo test --release -p devledger-infrastructure --test discovery_perf -- --ignored --nocapture
cargo test --release -p devledger-infrastructure --test history_perf -- --ignored --nocapture   # 120k commits
```

## Testing the keyring

The real Secret Service round trip is an ignored test. In a headless session:

```sh
mkdir -p ~/.local/share/keyrings && echo -n login > ~/.local/share/keyrings/default
dbus-run-session -- sh -c 'echo -n pw | gnome-keyring-daemon --unlock --components=secrets -f & \
  sleep 3; cargo test -p devledger-infrastructure --test credentials -- --include-ignored'
```

GitHub tests use a local mock server and never contact github.com.

## Trying the UI without a desktop session

CI and agents have no display. A virtual X server is enough for a smoke test:

```sh
sudo apt install xvfb xdotool imagemagick
Xvfb :99 -screen 0 1400x900x24 &
DISPLAY=:99 GDK_BACKEND=x11 GSK_RENDERER=cairo XDG_DATA_HOME=/tmp/dl cargo run &
DISPLAY=:99 import -window root shot.png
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
