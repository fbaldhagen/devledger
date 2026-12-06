# DevLedger

A native Linux desktop workspace for managing software projects, exploring Git
history, comparing local and remote state, and preserving engineering
knowledge. Built with Rust and GTK 4, targeting Linux Mint (Cinnamon).

## Install

On Linux Mint 22 (or Ubuntu 24.04), with a package built as below:

```sh
sudo apt install ./dist/devledger_0.1.0-1_amd64.deb
```

Build it from source (needs the Rust toolchain from `rust-toolchain.toml`,
`build-essential`, `pkg-config`, `libgtk-4-dev` and `git`):

```sh
cargo build --release --locked
packaging/build-deb.sh          # writes dist/devledger_<version>-1_<arch>.deb
```

Or run it without installing: `cargo run --release`.

DevLedger needs GTK 4.14 or newer, Git 2.35 or newer, and `sh` and `kill`.
A Secret Service provider (GNOME Keyring on Mint) keeps the GitHub token in
the system keyring; without one the token lasts only for the session. See
[ADR 0021](docs/decisions/0021-packaging-licence-and-identity.md).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE).