# 0003. GTK 4 without libadwaita

- Status: accepted
- Date: 2026-10-22

## Context

The primary target is Linux Mint with Cinnamon. libadwaita carries GNOME
design conventions and its own styling that clash with a traditional desktop
workspace.

## Decision

Use GTK 4 directly (`gtk4` crate, `v4_14` feature, matching Mint 22). Do not
depend on libadwaita. Use GTK's supported styling and keep custom CSS minimal.

## Consequences

- Native look under Cinnamon themes; fewer GNOME-specific assumptions.
- Some higher-level widgets (for example split views, status pages) must be
  composed from GTK primitives.
- Mint 21 (GTK 4.6) is not supported.
