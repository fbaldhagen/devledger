# 0021. Packaging, licence and application identity

- Status: accepted
- Date: 2026-12-06

## Context

Phase 7 starts with what a user needs to install and recognise the program:
spec §2.2 asks for "a Linux-native package suitable for Linux Mint" and §14
for a documented distribution format. The project had no licence, a
placeholder application id, no desktop entry and no icon.

## Decision

### Licence: GPL-3.0-or-later

The program is a desktop application, not a library, and its natural
neighbours (GTK is LGPL, Git is GPL-2.0) are copyleft. GPL-3.0-or-later keeps
the application and any derivative open, and is compatible with every
dependency in `Cargo.lock` (permissive licences and the LGPL). `LICENSE` holds
the standard text; `Cargo.toml` says `license = "GPL-3.0-or-later"` once in the
workspace and each crate inherits it. A permissive licence (MIT or
Apache-2.0) would have been the alternative; changing later needs every
contributor's agreement, so the choice is made before outside contributions.

### Application id: `dev.fbaldhagen.DevLedger`

A reverse-DNS id must sit under a domain the author controls. The author's own
domain is better than a GitHub-based id because it survives renaming the
GitHub account and can be verified by Flathub later. The id is the single
name of: the GTK application id, the window class
(`glib::set_prgname`, matched by the desktop entry's `StartupWMClass`), the
desktop entry, the AppStream component, and the icon.

The data and configuration directories are named after the program
(`devledger`), **not** after the id, so changing the id moves nobody's data.

### Files in `packaging/`

| File | Installed to |
|---|---|
| `dev.fbaldhagen.DevLedger.desktop` | `/usr/share/applications/` |
| `dev.fbaldhagen.DevLedger.metainfo.xml` | `/usr/share/metainfo/` |
| `icons/dev.fbaldhagen.DevLedger.svg` | `/usr/share/icons/hicolor/scalable/apps/` |
| `build-deb.sh` | builds `dist/devledger_<version>-1_<arch>.deb` |

The window's icon is looked up **by name** from the icon theme
(`Window::set_default_icon_name`, called from the application's `startup`
handler because GTK must be initialised first), so no icon is compiled into
the binary and the packaged SVG is the single source.

### The `.deb` is built with plain `dpkg-deb`

No Rust packaging crate (`cargo-deb`) was added: the package is one binary and
four data files, a shell script is short enough to read, and the dependency
policy of the spec ("justify each significant addition") is kept. The script
reads the version from `Cargo.toml`, sets file times from `SOURCE_DATE_EPOCH`
(default: the last commit) so the same input gives the same package, and
compresses with xz so older `dpkg` versions can read it.

Dependencies, and why:

- `libgtk-4-1 (>= 4.14)`: the build enables the GTK 4.14 API. (`dpkg-shlibdeps`
  derives only `>= 4.12`; the stricter bound is deliberate.)
- `git (>= 1:2.35)`: all repository access goes through the Git CLI.
- `procps`: `kill`, used to stop the whole process group of a cancelled fetch.
- `libc6 (>= 2.39)`: from `dpkg-shlibdeps`; the release is built on Ubuntu 24.04.
- Recommends `gnome-keyring`: a Secret Service provider for the GitHub token;
  without one the token is kept in memory for the session (ADR 0010).

### A test keeps the pieces in step

`crates/devledger/tests/packaging.rs` fails if the id in the code, the three
file names, the desktop entry, the AppStream component, the licence, the newest
release version and the package script drift apart (12 mutants, all caught).
Bumping the version in `Cargo.toml` therefore requires adding a `<release>` to
the metainfo, which is intended.

### CI

A `package` job builds the release binary and the `.deb`, validates the
desktop entry and the AppStream file (errors fail the job; warnings do not),
runs `lintian`, installs the package, and uploads it as a workflow artifact.

## Consequences

- Users on Mint 22 can install with `sudo apt install ./devledger_0.1.0-1_amd64.deb`.
- The `Maintainer` address in the package is a placeholder
  (`noreply@fbaldhagen.dev`); set `DEVLEDGER_MAINTAINER` to override it.
- The homepage in `Cargo.toml` and the metainfo is `https://fbaldhagen.dev`,
  which should be replaced by the project page once it exists.
- Not provided: screenshots in the metainfo (needed for a software-centre
  listing), PNG icon sizes (the scalable SVG is used by every current
  toolkit), a man page, and a Flatpak (spec §14: after the application is
  stable; Fetch needs `sh`, `kill` and `/proc`, which the sandbox must allow).
- The package contains a binary built on Ubuntu 24.04; it is not meant for older
  distributions.
