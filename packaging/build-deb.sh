#!/bin/sh
# Builds a Debian package (for Linux Mint 22 / Ubuntu 24.04 and newer) from an
# already built release binary. Needs only dpkg-deb: no extra Rust tooling.
#
#   cargo build --release --locked
#   packaging/build-deb.sh            # writes dist/devledger_<version>-1_<arch>.deb
#
# Optional environment:
#   DEVLEDGER_BINARY      path to the binary (default: target/release/devledger)
#   DEVLEDGER_MAINTAINER  "Name <address>" for the package's Maintainer field
#   SOURCE_DATE_EPOCH     fixes file times so the same input gives the same package
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

app_id="dev.fbaldhagen.DevLedger"
binary="${DEVLEDGER_BINARY:-target/release/devledger}"
maintainer="${DEVLEDGER_MAINTAINER:-Fredrik Baldhagen <baldhagen@gmail.com>}"

version=$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' Cargo.toml)
[ -n "$version" ] || { echo "cannot read the version from Cargo.toml" >&2; exit 1; }
[ -x "$binary" ] || { echo "no executable at $binary; run: cargo build --release --locked" >&2; exit 1; }
command -v dpkg-deb >/dev/null || { echo "dpkg-deb is required" >&2; exit 1; }

arch=$(dpkg --print-architecture)
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --pretty=%ct 2>/dev/null || date +%s)}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

install -Dm755 "$binary" "$stage/usr/bin/devledger"
install -Dm644 "packaging/$app_id.desktop" "$stage/usr/share/applications/$app_id.desktop"
install -Dm644 "packaging/$app_id.metainfo.xml" "$stage/usr/share/metainfo/$app_id.metainfo.xml"
install -Dm644 "packaging/icons/$app_id.svg" "$stage/usr/share/icons/hicolor/scalable/apps/$app_id.svg"

doc="$stage/usr/share/doc/devledger"
mkdir -p "$doc"
cat > "$doc/copyright" <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: DevLedger
Source: https://fbaldhagen.dev

Files: *
Copyright: 2026 Fredrik Baldhagen
License: GPL-3.0+

License: GPL-3.0+
 This program is free software: you can redistribute it and/or modify it
 under the terms of the GNU General Public License as published by the Free
 Software Foundation, either version 3 of the License, or (at your option)
 any later version.
 .
 This program is distributed in the hope that it will be useful, but WITHOUT
 ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for
 more details.
 .
 On Debian systems, the complete text of the GNU General Public License
 version 3 can be found in /usr/share/common-licenses/GPL-3.
COPYRIGHT
printf 'devledger (%s-1) unstable; urgency=medium\n\n  * Packaged release.\n\n -- %s  %s\n' \
    "$version" "$maintainer" "$(date -R -d "@$epoch")" | gzip -9n > "$doc/changelog.Debian.gz"

find "$stage" -exec touch -h -d "@$epoch" {} +
find "$stage" -type d -exec chmod 755 {} +

size_kib=$(du -sk "$stage" | cut -f1)
mkdir -p "$stage/DEBIAN"
# Depends, and why:
#   libgtk-4-1 >= 4.14  the toolkit (the build uses the 4.14 API; pulls in GLib, Cairo, Pango)
#   git >= 1:2.35       DevLedger reads and fetches repositories through the Git command line
#   procps              `kill`, used to stop a cancelled fetch's whole process group
#   libc6               the C library
# Recommends: a Secret Service provider, so the GitHub token is kept in the system keyring.
cat > "$stage/DEBIAN/control" <<CONTROL
Package: devledger
Version: $version-1
Architecture: $arch
Maintainer: $maintainer
Installed-Size: $size_kib
Depends: libgtk-4-1 (>= 4.14), git (>= 1:2.35), procps, libc6 (>= 2.39)
Recommends: gnome-keyring
Section: devel
Priority: optional
Description: Git explorer with projects, journal and decision records
 DevLedger is a native desktop workspace for a developer's projects. It
 collects local and GitHub repositories into projects, shows the real commit
 graph, keeps uncommitted, unpushed and diverged work apart, and stores
 journal entries, architectural decision records and next actions next to
 the code. Notes stay on the local computer.
CONTROL
chmod 644 "$stage/DEBIAN/control"

mkdir -p dist
out="dist/devledger_$version-1_$arch.deb"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$out" >/dev/null
echo "$out"
